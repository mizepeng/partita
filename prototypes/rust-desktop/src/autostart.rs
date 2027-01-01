//! 开机自动启动：当前用户的登录计划任务，以普通权限只启动一个轻量的跳板。规则与 WPF 版 `Core/AutoStart.cs` 一致。
//!
//! 跳板等资源管理器的桌面就绪以后，让资源管理器启动真正的主程序，然后退出。主程序不能直接由计划任务启动：
//! 任务里的进程在一个作业对象里，主程序再打开的程序会继承它的限制。跳板失败时也绝不自己运行主程序。
//! 建任务失败才退回注册表的 Run 项，两者只留一个。这些接口都只在用完就退出的子进程里用。

use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL, LocalFree, VARIANT_FALSE};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN, TASK_VALIDATE_ONLY, TaskScheduler};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::core::{BSTR, Error, HSTRING, PCWSTR, PWSTR, Result, w};

use crate::metrics::{log, now};
use crate::{single, text};

/// 经跳板启动时主程序带的参数。
pub const STARTED: &str = "--autostart";

/// 计划任务启动跳板时带的参数。
pub const LAUNCHER: &str = "--autostart-launch";

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// 任务管理器里启用还是禁用记在这里。
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

/// Run 项的名称和计划任务名称的开头。安装好的程序和 WPF 版用同一份，换了版本还是那一个，卸载时也删得掉。
/// 没有安装的用另一份，不碰它。
fn names() -> (PCWSTR, &'static str) {
	if single::installed() { (w!("MyDesktop"), "MyDesktop 开机启动") } else { (w!("PartitaRust"), "PartitaRust 开机启动") }
}

/// Run 项的命令行最多这么长，再长系统会悄悄忽略。
const LONGEST: usize = 260;

/// 跳板最多等资源管理器的桌面这么久，正常几秒内就绪。
const PATIENCE: f64 = 180.0;

/// 提示用户以后再试时等这么久。
const AGAIN: f64 = 30.0;

struct Owned(HANDLE);

impl Drop for Owned {
	fn drop(&mut self) {
		let _ = unsafe { CloseHandle(self.0) };
	}
}

/// 当前用户的安全标识，写成文字。
pub fn user() -> Result<String> {
	owner(unsafe { GetCurrentProcess() })
}

/// 一个进程是哪个用户的，写成文字。
pub fn owner(process: HANDLE) -> Result<String> {
	unsafe {
		let mut token = HANDLE::default();
		OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
		let token = Owned(token);
		let mut size = 0;
		let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut size);
		// 里面有指针，要按指针对齐。
		let mut content = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
		GetTokenInformation(token.0, TokenUser, Some(content.as_mut_ptr().cast()), size, &mut size)?;
		let mut text = PWSTR::null();
		ConvertSidToStringSidW((*content.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text)?;
		let sid = text.to_string().unwrap_or_default();
		LocalFree(Some(HLOCAL(text.0.cast())));
		Ok(sid)
	}
}

fn escape(text: &str) -> String {
	let mut all = String::with_capacity(text.len());
	for c in text.chars() {
		match c {
			'&' => all.push_str("&amp;"),
			'<' => all.push_str("&lt;"),
			'>' => all.push_str("&gt;"),
			'"' => all.push_str("&quot;"),
			'\'' => all.push_str("&apos;"),
			_ => all.push(c),
		}
	}
	all
}

/// 登录时启动，普通权限、普通优先级。任务默认的优先级低于正常，还会限制时长、在用电池时不启动，都要改掉。
fn describe(user: &str, program: &str, arguments: &str, enabled: bool) -> String {
	let (user, program, arguments, about) = (escape(user), escape(program), escape(arguments), escape(text::autostart_description()));
	format!(
		r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>{about}</Description></RegistrationInfo>
<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings>
<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
<AllowHardTerminate>false</AllowHardTerminate>
<StartWhenAvailable>false</StartWhenAvailable>
<IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
<AllowStartOnDemand>true</AllowStartOnDemand>
<Enabled>{enabled}</Enabled>
<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
<Priority>4</Priority>
</Settings>
<Actions Context="Author"><Exec><Command>{program}</Command><Arguments>{arguments}</Arguments></Exec></Actions>
</Task>
"#
	)
}

/// 任务说明里一个元素的文字。系统交回来的内容有没有给引号转义说不准，所以都还原成原来的文字。
fn element(task: &str, name: &str) -> Option<String> {
	let after = task.split_once(&format!("<{name}>"))?.1;
	let text = after.split_once(&format!("</{name}>"))?.0;
	Some([("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&amp;", "&")].iter().fold(text.trim().to_owned(), |text, (from, to)| text.replace(from, to)))
}

/// 按 `CommandLineToArgvW` 的规则给一个参数加引号：有空白或引号时整个括起来，引号前和末尾的反斜杠成对写。
pub fn quote(argument: &str) -> String {
	if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
		return argument.to_owned();
	}
	enclosed(argument)
}

/// 和 [`quote`] 一样，没有空白也括起来。
pub fn enclosed(argument: &str) -> String {
	let mut text = String::from("\"");
	let mut slashes = 0;
	for c in argument.chars() {
		if c == '\\' {
			slashes += 1;
			continue;
		}
		text.extend(std::iter::repeat_n('\\', if c == '"' { slashes * 2 + 1 } else { slashes }));
		slashes = 0;
		text.push(c);
	}
	text.extend(std::iter::repeat_n('\\', slashes * 2));
	text.push('"');
	text
}

fn program() -> Result<String> {
	Ok(std::env::current_exe()?.to_string_lossy().into_owned())
}

/// 任务写明是哪个用户的，几个用户各有一个。用户名要和 WPF 版、安装程序取到的一样，环境变量不一定。
fn task_name() -> BSTR {
	let (mut name, mut length) = ([0; 257], 257);
	let name = match unsafe { GetUserNameW(Some(PWSTR(name.as_mut_ptr())), &mut length) } {
		Ok(()) => String::from_utf16_lossy(&name[..(length as usize).saturating_sub(1)]),
		Err(_) => std::env::var("USERNAME").unwrap_or_default(),
	};
	BSTR::from(format!("{}（{name}）", names().1))
}

fn tasks() -> Result<ITaskFolder> {
	unsafe {
		let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
		let here = VARIANT::default();
		service.Connect(&here, &here, &here, &here)?;
		service.GetFolder(&BSTR::from("\\"))
	}
}

fn missing(error: &Error) -> bool {
	error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
}

/// `only_check` 时只请系统检查写得对不对，不真的建。
fn register(folder: &ITaskFolder, arguments: &str, enabled: bool, only_check: bool) -> Result<()> {
	let none = VARIANT::default();
	let content = BSTR::from(describe(&user()?, &program()?, arguments, enabled));
	let flags = if only_check { TASK_VALIDATE_ONLY } else { TASK_CREATE_OR_UPDATE };
	unsafe { folder.RegisterTask(&task_name(), &content, flags.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none) }.map(|_| ()).or_else(|error| {
		// 只检查时没有任务可以交回来，库把空指针当成出错。
		if only_check && error.code().is_ok() { Ok(()) } else { Err(error) }
	})
}

fn value(key: PCWSTR, kind: windows::Win32::System::Registry::REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
	let mut size = 0;
	unsafe { RegGetValueW(HKEY_CURRENT_USER, key, names().0, kind, None, None, Some(&mut size)) }.ok().ok()?;
	let mut content = vec![0u8; size as usize];
	unsafe { RegGetValueW(HKEY_CURRENT_USER, key, names().0, kind, None, Some(content.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
	content.truncate(size as usize);
	Some(content)
}

/// 最低位是 1 表示在任务管理器里被禁用。
fn is_approved(state: Option<&[u8]>) -> bool {
	state.and_then(|s| s.first()).is_none_or(|first| first & 1 == 0)
}

/// Run 项启动的是当前这个程序时，它的参数。
fn registry_arguments() -> Option<String> {
	let content = value(RUN, RRF_RT_REG_SZ)?;
	let wide: Vec<u16> = content.as_chunks::<2>().0.iter().map(|&pair| u16::from_ne_bytes(pair)).take_while(|&c| c != 0).collect();
	let command = String::from_utf16_lossy(&wide);
	program().is_ok_and(|own| text::fold(&command).contains(&text::fold(&own))).then(|| after_program(&command).to_owned())
}

/// 命令行里程序后面的部分。
fn after_program(command: &str) -> &str {
	let command = command.trim_start();
	let end = match command.strip_prefix('"') {
		Some(rest) => rest.find('"').map(|i| i + 2),
		None => command.find(' '),
	};
	end.map_or("", |end| command[end..].trim())
}

/// 有启动当前这个程序的 Run 项，也没有在任务管理器里被禁用。
pub fn runs_from_registry() -> bool {
	registry_arguments().is_some() && is_approved(value(APPROVED, RRF_RT_REG_BINARY).as_deref())
}

fn forget(key: PCWSTR) -> Result<()> {
	let done = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, names().0) };
	if done == ERROR_FILE_NOT_FOUND { Ok(()) } else { done.ok() }
}

/// 当前用户的任务开着没有、参数是什么。启动的不是当前这个程序时不算，那是换过安装位置留下的。
fn read_task(folder: &ITaskFolder) -> Result<Option<(bool, String)>> {
	unsafe {
		let task = match folder.GetTask(&task_name()) {
			Ok(task) => task,
			Err(error) if missing(&error) => return Ok(None),
			Err(error) => return Err(error),
		};
		let (content, own) = (String::from_utf16_lossy(&task.Xml()?), program()?);
		if !element(&content, "Command").is_some_and(|command| text::same(&command, &own)) {
			return Ok(None);
		}
		Ok(Some((task.Enabled()? != VARIANT_FALSE, element(&content, "Arguments").unwrap_or_default())))
	}
}

/// 现在开着没有。
pub fn is_on() -> bool {
	tasks().and_then(|folder| read_task(&folder)).map(|task| task.is_some_and(|t| t.0)).unwrap_or_else(|error| {
		log(format_args!("开机启动：读不了计划任务，只看 Run 项：{error}"));
		false
	}) || runs_from_registry()
}

/// 打开或者关掉。`arguments` 是启动时要带上的其他参数。
pub fn set(on: bool, arguments: &str) -> Result<()> {
	if !on {
		// 先删 Run 项，任务计划程序出错时至少它已经没了。
		forget(RUN)?;
		forget(APPROVED)?;
		return match unsafe { tasks()?.DeleteTask(&task_name(), 0) } {
			Err(error) if !missing(&error) => Err(error),
			_ => Ok(()),
		};
	}
	if let Err(error) = tasks().and_then(|folder| register(&folder, format!("{LAUNCHER} {arguments}").trim_end(), true, false)) {
		// 被策略禁止、被安全软件拦截等，原因各不相同，都退回 Run 项。
		log(format_args!("开机启动：建计划任务失败，改用 Run 项：{error}"));
		let command = format!("{} {STARTED} {arguments}", quote(&program()?));
		let command = HSTRING::from(command.trim_end());
		if command.len() > LONGEST {
			return Err(Error::new(error.code(), text::autostart_too_long()));
		}
		let mut content = command.to_vec();
		content.push(0);
		unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, names().0, REG_VALUE_TYPE(REG_SZ.0).0, Some(content.as_ptr().cast()), (content.len() * 2) as u32) }.ok()?;
		return forget(APPROVED);
	}
	forget(RUN)?;
	forget(APPROVED)
}

/// 直接启动主程序的参数换成启动跳板的，其余的原样留着。
fn by_launcher(arguments: &str) -> String {
	let is_started = |word: &str| word.eq_ignore_ascii_case(STARTED);
	if arguments.split(' ').any(is_started) {
		arguments.split(' ').map(|word| if is_started(word) { LAUNCHER } else { word }).collect::<Vec<_>>().join(" ")
	} else {
		format!("{LAUNCHER} {arguments}").trim_end().to_owned()
	}
}

/// 旧的开机启动方式换成跳板，规则与 WPF 版的 `AutoStart.Migrate` 一致。由子进程来做，没做成就保留原来的，下次再试。
///
/// 安装程序勾选开机启动时写的是 Run 项，1.0.9 的计划任务直接启动主程序。在任务管理器里禁用了的 Run 项是用户自己关的，不动它。
pub fn settle() -> Result<()> {
	let folder = tasks()?;
	if let Some((enabled, arguments)) = read_task(&folder)?
		&& !arguments.split(' ').any(|word| word.eq_ignore_ascii_case(LAUNCHER))
	{
		register(&folder, &by_launcher(&arguments), enabled, false)?;
		log("开机启动：直接启动主程序的计划任务已换成跳板");
	}
	let Some(arguments) = registry_arguments() else {
		return Ok(());
	};
	if !runs_from_registry() {
		log("开机启动：Run 项在任务管理器里被禁用，保持原样");
		return Ok(());
	}
	// 建好以后才删 Run 项，免得开机启动两次，也免得都没了。
	register(&folder, &by_launcher(&arguments), true, false)?;
	forget(RUN)?;
	forget(APPROVED)?;
	log("开机启动：Run 项已换成计划任务跳板");
	Ok(())
}

/// 子进程这一侧：把开关反过来，启动时要带上的参数从标准输入来，出错的原因写到标准输出。
pub fn serve() -> Result<()> {
	let mut content = String::new();
	std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut content)?;
	let arguments: String = serde_json::from_str(&content).unwrap_or_default();
	let on = !is_on();
	match set(on, &arguments) {
		Ok(()) => log(format_args!("开机启动：已{}", if on { "打开" } else { "关掉" })),
		Err(error) => println!("{}", error.message()),
	}
	Ok(())
}

/// 跳板：等桌面就绪，交给资源管理器启动主程序。`running` 告诉主程序是不是已经在运行。
pub fn launch(arguments: &str, running: impl Fn() -> bool) {
	let mut limit = PATIENCE;
	log(format_args!("开机跳板：已启动，参数：{arguments}"));
	loop {
		let Err(error) = hand_over(arguments, limit, &running) else {
			return;
		};
		let waited = now();
		log(format_args!("开机跳板：等了 {waited:.0} 秒，没能交给资源管理器：{error}"));
		if !crate::ask::retry(text::autostart_title(), &text::desktop_not_ready(waited.round() as u32, &error.message())) {
			return;
		}
		limit = now() + AGAIN;
	}
}

fn hand_over(arguments: &str, limit: f64, running: &impl Fn() -> bool) -> Result<()> {
	let own = program()?;
	let folder = Path::new(&own).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
	loop {
		if running() {
			log("开机跳板：主程序已经在运行");
			return Ok(());
		}
		// 先看桌面窗口出来没有，再去连资源管理器的接口，免得它还没启动时去创建它。
		let done = if crate::desktop::host::find().is_some() {
			crate::launch::through_explorer(&own, arguments, &folder)
		} else {
			Err(Error::new(ERROR_FILE_NOT_FOUND.to_hresult(), text::no_desktop_window()))
		};
		match done {
			Ok(()) => {
				log(format_args!("开机跳板：桌面就绪，用了 {:.2} 秒", now()));
				return Ok(());
			}
			Err(error) if now() >= limit => return Err(error),
			Err(_) => std::thread::sleep(Duration::from_millis(250)),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn arguments_are_quoted_like_the_system_parses_them() {
		for (from, to) in [("--data", "--data"), ("", "\"\""), ("a b", "\"a b\""), ("C:\\a b\\", "\"C:\\a b\\\\\""), ("a\"b", "\"a\\\"b\""), ("a\\\"b", "\"a\\\\\\\"b\""), ("C:\\dir\\", "C:\\dir\\")] {
			assert_eq!(quote(from), to);
		}
	}

	#[test]
	fn a_disabled_run_value_is_not_enabled() {
		assert!(is_approved(None));
		assert!(is_approved(Some(&[2, 0, 0, 0])) && is_approved(Some(&[6, 0, 0, 0])));
		assert!(!is_approved(Some(&[3, 0, 0, 0])) && !is_approved(Some(&[7, 0, 0, 0])));
	}

	#[test]
	fn the_task_keeps_special_characters() {
		let arguments = "--autostart-launch --data \"C:\\<x> & '&lt;\"";
		let task = describe("S-1-5-21", "C:\\A & B\\p.exe", arguments, false);
		assert!(task.contains("<Command>C:\\A &amp; B\\p.exe</Command>"));
		assert!(task.contains("<Arguments>--autostart-launch --data &quot;C:\\&lt;x&gt; &amp; &apos;&amp;lt;&quot;</Arguments>"));
		assert_eq!((element(&task, "Command").as_deref(), element(&task, "Arguments").as_deref()), (Some("C:\\A & B\\p.exe"), Some(arguments)));
		assert!(element(&task, "Nothing").is_none() && task.contains("<Enabled>false</Enabled>\n<ExecutionTimeLimit>"));
		assert_eq!(task.matches("<UserId>S-1-5-21</UserId>").count(), 2);
	}

	#[test]
	fn old_ways_are_handed_to_the_launcher() {
		for (command, rest) in [
			("\"C:\\Program Files\\Partita\\MyDesktop.exe\" --autostart", "--autostart"),
			(" \"C:\\a b.exe\"  --autostart --data \"D:\\x y\" ", "--autostart --data \"D:\\x y\""),
			("C:\\a.exe --autostart", "--autostart"),
			("C:\\a.exe", ""),
			("\"C:\\a.exe\"", ""),
		] {
			assert_eq!(after_program(command), rest);
		}
		for (from, to) in [("--autostart", "--autostart-launch"), ("--AutoStart --data \"D:\\x  y\"", "--autostart-launch --data \"D:\\x  y\""), ("", "--autostart-launch"), ("--data D:\\x", "--autostart-launch --data D:\\x")] {
			assert_eq!(by_launcher(from), to);
		}
	}

	/// 测试程序不是安装好的那个，只动自己的名称。
	#[test]
	fn others_keep_their_own_names() {
		let task = String::from_utf16_lossy(&task_name());
		assert_eq!(unsafe { names().0.to_string() }.unwrap(), "PartitaRust");
		assert!(task.starts_with("PartitaRust 开机启动（") && task.len() > "PartitaRust 开机启动（）".len(), "{task}");
	}

	/// 只请系统检查写得对不对，什么也不建。
	#[test]
	fn the_system_accepts_the_task() {
		use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
		unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().unwrap();
		register(&tasks().unwrap(), "--autostart-launch --data \"C:\\a & b\"", true, true).unwrap();
	}
}
