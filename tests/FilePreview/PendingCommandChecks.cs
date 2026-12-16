using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	// 只检查是否应继续原命令，不向 Shell 发送删除或改名，也不使用回收站。
	static async Task PendingCommandChecks(string report)
	{
		var owner = new Window { ShowInTaskbar = false, Width = 360, Height = 240 };
		owner.Show();
		var path = Local("closing-video.mp4");
		var side = Local("closing-side.txt");
		File.Copy(Local("clip.mp4"), path);
		File.WriteAllText(side, "old");
		var item = FenceItem.Create(new FileInfo(path));
		var other = FenceItem.Create(new FileInfo(side));
		try
		{
			using (var first = new PreviewMediaClose(path))
			using (var second = new PreviewMediaClose(path))
			{
				var unrelated = PreviewMediaClose.RunAsync(owner, [other], () => false);
				Check(unrelated.IsCompletedSuccessfully && await unrelated, "另一分区的无关文件不等待");
				var pending = PreviewMediaClose.RunAsync(owner, [other, item], () => true);
				Check(!pending.IsCompleted && !await PreviewMediaClose.RunAsync(owner, [item], () => true), "多选只接收一次命令");
				first.Complete();
				Check(!pending.IsCompleted, "同一文件的两个播放器必须都完成清理");
				second.Complete();
				Check(await pending, "原选区及文件未变时允许继续");
			}
			async Task<bool> Allowed(Action change, Func<bool>? valid = null)
			{
				using var close = new PreviewMediaClose(path);
				var result = PreviewMediaClose.RunAsync(owner, [item, other], valid ?? (() => true));
				Check(!result.IsCompleted, "针对正在关闭媒体的命令必须让出界面线程");
				change();
				close.Complete();
				return await result;
			}
			Check(!await Allowed(() => { }, () => false), "改选、锁定或退出时取消原操作");
			Check(!await Allowed(PreviewMediaClose.Interrupt), "锁屏或开启隐私后不能恢复之前的命令");
			Check(!await Allowed(() => PreviewMediaClose.ForegroundChanged(-1)), "原窗口未激活时换前台也不能延后抢回焦点");
			// 两个分区各自先选中一个项目，再登记到同一管理器。只用内存选区，不启动桌面接管。
			var manager = new FenceManager(new AppSettings { GlassAutoCapture = false });
			var left = new FenceWindow(manager, new FenceSettings());
			var right = new FenceWindow(manager, new FenceSettings());
			var zones = (IList<FenceWindow>)manager.Windows;
			try
			{
				((IList<FenceItem>)left.Items).Add(item);
				((IList<FenceItem>)right.Items).Add(other);
				((ListBox)left.FindName("ItemsList")).SelectedItem = item;
				((ListBox)right.FindName("ItemsList")).SelectedItem = other;
				zones.Add(left);
				zones.Add(right);
				var selection = manager.AllSelectedItems();
				bool Valid() => manager.CanResumeDelete(selection);
				Check(selection.Count == 2 && await Allowed(() => { }, Valid), "跨分区多选保留原文件及顺序");
				Check(!await Allowed(() => right.Model.PasswordLocked = true, Valid), "另一个选中分区锁定时不删除任何项目");
				right.Model.PasswordLocked = false;
				Check(!await Allowed(() => manager.Settings.PrivacyMode = true, Valid), "隐私模式下不继续原删除");
				manager.Settings.PrivacyMode = false;
				Check(!await Allowed(() =>
				{
					left.ClearSelection();
					((ListBox)left.FindName("ItemsList")).SelectedItem = item;
				}), "即使改选后恢复原选项也作废旧命令");
				Check(!await Allowed(() =>
				{
					string previous = item.RenameText;
					item.RenameText += "x";
					item.RenameText = previous;
				}), "改名框文字变化又恢复时不提交旧名称");
				Check(!await Allowed(right.ClearSelection, Valid), "另一分区取消选择时不继续删除");
			}
			finally
			{
				zones.Clear();
				left.CloseForReal();
				right.CloseForReal();
			}
			Check(!await Allowed(() =>
			{
				owner.Hide();
				owner.Show();
			}), "原窗口隐藏后重新显示也不得继续");
			Check(!await Allowed(() => File.AppendAllText(side, "changed")), "任意一个选中文件变化时取消整组操作");
			Check(!await Allowed(() =>
			{
				var modified = File.GetLastWriteTimeUtc(path);
				File.Move(path, path + ".old");
				File.Copy(path + ".old", path);
				File.SetLastWriteTimeUtc(path, modified);
			}), "同名同长度同修改时间的新文件也不能继承旧命令");
			Check(!await Allowed(() =>
			{
				var key = new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(owner), Environment.TickCount, Key.Escape)
				{
					RoutedEvent = Keyboard.PreviewKeyDownEvent,
					Handled = true,
				};
				owner.RaiseEvent(key);
			}), "其他控件已处理的 Esc 仍能取消等待");
			using (var canceled = new PreviewMediaClose(path))
			{
				var result = PreviewMediaClose.RunAsync(owner, [item], () => true);
				canceled.Dispose();
				Check(!await result, "超时或清理异常不执行旧命令");
			}
			using (var closing = new PreviewMediaClose(path))
			{
				var result = PreviewMediaClose.RunAsync(owner, [item], () => true);
				using (var reopened = new PreviewMediaClose(path))
				{
					reopened.Complete();
				}
				closing.Complete();
				Check(!await result, "同一文件再开再关后旧操作失效");
			}
			using (var registered = new PreviewMediaClose(path))
			{
				var modified = File.GetLastWriteTimeUtc(path);
				File.Move(path, path + ".before");
				File.Copy(path + ".before", path);
				File.SetLastWriteTimeUtc(path, modified);
				Check(!await PreviewMediaClose.RunAsync(owner, [item], () => true), "媒体登记后命令到达前同名文件被替换");
			}
			using (var pending = new PreviewMediaClose(path))
			{
				int emitted = 0;
				Task<bool> Request() => PreviewMediaClose.RunAsync(owner, [item], () => true, () =>
				{
					emitted++;
					var nested = PreviewMediaClose.RunAsync(owner, [item], () => true, () => emitted++);
					Check(nested.IsCompletedSuccessfully && !nested.Result, "原命令返回前不能重入");
				});
				var original = Request();
				var duplicate = owner.Dispatcher.InvokeAsync(Request).Task.Unwrap();
				pending.Complete();
				pending.Dispose();
				Check(!await duplicate && await original && emitted == 1, "就绪前排入的重复命令只派发一次");
			}
			Check(!await Allowed(owner.Close), "命令所属窗口关闭后不再执行");
			File.AppendAllText(report, "media commands: same file, multiple players, selection, replacement, cancel and close OK\n");
		}
		finally
		{
			if (owner.IsVisible)
			{
				owner.Close();
			}
		}
	}
}
