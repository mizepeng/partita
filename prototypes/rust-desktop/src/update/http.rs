//! 用系统自带的 WinHTTP 取东西，只在更新的子进程里用。跟着系统的代理设置走，跳转由系统处理，不会从 https 跳到 http。

use std::ffi::c_void;
use std::io::Read;

use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Networking::WinHttp::{
	URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_URL,
	WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_CUSTOM, WINHTTP_QUERY_STATUS_CODE, WINHTTP_QUERY_STATUS_TEXT, WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
	WinHttpQueryHeaders, WinHttpQueryOption, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

/// 用完就关的句柄。
struct Handle(*mut c_void);

impl Handle {
	fn new(handle: *mut c_void) -> Result<Self> {
		if handle.is_null() { Err(Error::from_thread()) } else { Ok(Self(handle)) }
	}
}

impl Drop for Handle {
	fn drop(&mut self) {
		let _ = unsafe { WinHttpCloseHandle(self.0) };
	}
}

pub struct Client {
	session: Handle,
}

/// 收到了响应头，正文接着读。
pub struct Answer {
	pub status: u32,
	/// 状态码后面的说明，例如 `Not Found`。
	pub words: String,
	/// 跳转以后最终的地址。
	pub url: String,
	pub length: Option<u64>,
	request: Handle,
	_connection: Handle,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Verb {
	Get,
	/// 只要响应头。
	Head,
}

/// 环境变量里写了代理就用它，和 WPF 版一样。返回代理和不走代理的地址。
fn chosen_proxy(read: impl Fn(&str) -> Option<String>) -> Option<(String, String)> {
	let either = |name: &str| read(name).or_else(|| read(&name.to_lowercase())).filter(|value| !value.trim().is_empty());
	let proxy = either("HTTPS_PROXY").or_else(|| either("ALL_PROXY"))?;
	let proxy = proxy.trim().trim_end_matches('/');
	let proxy = proxy.strip_prefix("http://").unwrap_or(proxy);
	// 带用户名或者别的协议的，WinHTTP 用不了，改跟系统的。
	if proxy.contains("://") || proxy.contains('@') {
		return None;
	}
	Some((proxy.to_owned(), either("NO_PROXY").map(|list| list.replace(',', ";")).unwrap_or_default()))
}

impl Client {
	pub fn new(agent: &str) -> Result<Self> {
		let agent = HSTRING::from(agent);
		let session = match chosen_proxy(|name| std::env::var(name).ok()) {
			Some((proxy, bypass)) => {
				let bypass = HSTRING::from(bypass);
				let bypass = if bypass.is_empty() { PCWSTR::null() } else { PCWSTR(bypass.as_ptr()) };
				unsafe { WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_NAMED_PROXY, &HSTRING::from(proxy), bypass, 0) }
			}
			None => unsafe { WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0) },
		};
		Ok(Self { session: Handle::new(session)? })
	}

	/// 发出请求，等到响应头。`idle` 是每次等数据最多几秒，`headers` 每行一个。
	pub fn send(&self, verb: Verb, url: &str, headers: &str, idle: u32) -> Result<Answer> {
		let wide: Vec<u16> = url.encode_utf16().collect();
		let (mut host, mut path) = ([0u16; 256], [0u16; 2048]);
		let mut parts = URL_COMPONENTS {
			dwStructSize: size_of::<URL_COMPONENTS>() as u32,
			lpszHostName: windows::core::PWSTR(host.as_mut_ptr()),
			dwHostNameLength: host.len() as u32,
			lpszUrlPath: windows::core::PWSTR(path.as_mut_ptr()),
			dwUrlPathLength: path.len() as u32,
			..Default::default()
		};
		unsafe {
			WinHttpCrackUrl(&wide, 0, &mut parts)?;
			let connection = Handle::new(WinHttpConnect(self.session.0, PCWSTR(host.as_ptr()), parts.nPort, 0))?;
			let secure = if parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
			let verb = if verb == Verb::Get { w!("GET") } else { w!("HEAD") };
			let request = Handle::new(WinHttpOpenRequest(connection.0, verb, PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), secure))?;
			let wait = (idle * 1000) as i32;
			WinHttpSetTimeouts(request.0, wait, wait, wait, wait)?;
			let headers: Vec<u16> = headers.encode_utf16().collect();
			WinHttpSendRequest(request.0, (!headers.is_empty()).then_some(&headers), None, 0, 0, 0)?;
			WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
			let mut answer = Answer { status: 0, words: String::new(), url: String::new(), length: None, request, _connection: connection };
			answer.status = answer.header(WINHTTP_QUERY_STATUS_CODE, None).and_then(|text| text.parse().ok()).unwrap_or(0);
			answer.words = answer.header(WINHTTP_QUERY_STATUS_TEXT, None).unwrap_or_default();
			answer.length = answer.header(WINHTTP_QUERY_CONTENT_LENGTH, None).and_then(|text| text.parse().ok());
			answer.url = answer.read(|buffer, length| WinHttpQueryOption(answer.request.0, WINHTTP_OPTION_URL, buffer, length)).unwrap_or_default();
			Ok(answer)
		}
	}
}

impl Answer {
	pub fn ok(&self) -> bool {
		(200..300).contains(&self.status)
	}

	/// 响应头里名为 `name` 的一项。
	pub fn named(&self, name: &str) -> Option<String> {
		self.header(WINHTTP_QUERY_CUSTOM, Some(name))
	}

	fn header(&self, which: u32, name: Option<&str>) -> Option<String> {
		let name = name.map(HSTRING::from);
		let name = name.as_ref().map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
		self.read(|buffer, length| unsafe { WinHttpQueryHeaders(self.request.0, which, name, buffer, length, std::ptr::null_mut()) })
	}

	/// 先问多长再读。
	fn read(&self, ask: impl Fn(Option<*mut c_void>, *mut u32) -> Result<()>) -> Option<String> {
		let mut length = 0;
		if ask(None, &mut length).is_err_and(|error| error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()) {
			return None;
		}
		let mut buffer = vec![0u16; length as usize / 2 + 1];
		let mut length = (buffer.len() * 2) as u32;
		ask(Some(buffer.as_mut_ptr().cast()), &mut length).ok()?;
		Some(String::from_utf16_lossy(&buffer).trim_end_matches('\0').to_owned())
	}

	/// 整个正文，超过 `most` 字节就算错。
	pub fn body(mut self, most: u64) -> std::io::Result<Vec<u8>> {
		let mut body = Vec::new();
		(&mut self).take(most + 1).read_to_end(&mut body)?;
		if body.len() as u64 > most {
			return Err(std::io::Error::other("返回的内容太大"));
		}
		Ok(body)
	}
}

impl Read for Answer {
	fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
		let mut read = 0;
		unsafe { WinHttpReadData(self.request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut read) }?;
		Ok(read as usize)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn proxies_come_from_the_environment() {
		let with = |pairs: &'static [(&str, &str)]| chosen_proxy(move |name| pairs.iter().find(|p| p.0 == name).map(|p| p.1.to_owned()));
		assert_eq!(with(&[]), None);
		assert_eq!(with(&[("https_proxy", "http://127.0.0.1:7890/")]), Some(("127.0.0.1:7890".into(), String::new())));
		assert_eq!(with(&[("ALL_PROXY", "代理:1"), ("NO_PROXY", "a.com,b.com")]), Some(("代理:1".into(), "a.com;b.com".into())));
		assert_eq!(with(&[("HTTPS_PROXY", "socks5://127.0.0.1:1080")]), None);
		assert_eq!(with(&[("HTTPS_PROXY", " ")]), None);
	}
}
