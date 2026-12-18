use serde::Serialize;
use std::{
    process::{Child, Command, Stdio},
    sync::Mutex,
};

#[derive(Clone, Copy, Serialize)]
pub struct PowerSnapshot {
    pub supported: bool,
    pub active: bool,
}

#[derive(Default)]
pub struct PowerSession {
    child: Mutex<Option<Child>>,
}

impl PowerSession {
    pub fn state(&self) -> Result<PowerSnapshot, String> {
        let mut child = self.child.lock().map_err(|_| "无法访问防休眠状态")?;
        if let Some(process) = child.as_mut() {
            if let Some(status) = process
                .try_wait()
                .map_err(|error| format!("无法检查系统防休眠状态：{error}"))?
            {
                *child = None;
                if !status.success() {
                    return Err("系统防休眠断言已意外释放".into());
                }
            }
        }
        Ok(PowerSnapshot {
            supported: cfg!(target_os = "macos"),
            active: child.is_some(),
        })
    }

    pub fn set_active(&self, active: bool) -> Result<PowerSnapshot, String> {
        if !cfg!(target_os = "macos") {
            if active {
                return Err("防休眠目前仅支持 macOS".into());
            }
            return Ok(PowerSnapshot {
                supported: false,
                active: false,
            });
        }
        let mut child = self.child.lock().map_err(|_| "无法访问防休眠状态")?;
        if active {
            if let Some(process) = child.as_mut() {
                if process
                    .try_wait()
                    .map_err(|error| format!("无法检查系统防休眠状态：{error}"))?
                    .is_none()
                {
                    return Ok(PowerSnapshot {
                        supported: true,
                        active: true,
                    });
                }
                *child = None;
            }
            let mut process = Command::new("/usr/bin/caffeinate")
                .args(["-dims", "-w", &std::process::id().to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| format!("无法启用系统防休眠：{error}"))?;
            if let Some(status) = process
                .try_wait()
                .map_err(|error| format!("无法确认系统防休眠已启用：{error}"))?
            {
                return Err(format!("系统防休眠进程未能启动：{status}"));
            }
            *child = Some(process);
        } else if let Some(mut process) = child.take() {
            if process
                .try_wait()
                .map_err(|error| format!("无法确认系统防休眠已释放：{error}"))?
                .is_none()
            {
                process
                    .kill()
                    .map_err(|error| format!("无法释放系统防休眠：{error}"))?;
                process
                    .wait()
                    .map_err(|error| format!("无法确认系统防休眠已释放：{error}"))?;
            }
        }
        Ok(PowerSnapshot {
            supported: true,
            active,
        })
    }
}

impl Drop for PowerSession {
    fn drop(&mut self) {
        if let Ok(child) = self.child.get_mut()
            && let Some(mut process) = child.take()
        {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

#[tauri::command]
pub fn power_state(state: tauri::State<'_, PowerSession>) -> Result<PowerSnapshot, String> {
    state.state()
}

#[tauri::command]
pub fn power_set_active(
    state: tauri::State<'_, PowerSession>,
    active: bool,
) -> Result<PowerSnapshot, String> {
    state.set_active(active)
}
