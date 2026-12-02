/// Windows 下隐藏子进程的控制台窗口。
///
/// GUI 进程 spawn `ssh-keygen` 这类控制台程序时，Windows 默认会新建一个控制台
/// 窗口（黑框），任务栏会闪一下，也可能短暂抢走焦点。CreateProcess 时带上
/// `CREATE_NO_WINDOW` 即可避免。
pub fn hide_console_window(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}
