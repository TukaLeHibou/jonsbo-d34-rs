//! A handful of key=value lines in %APPDATA%\JonsboD34MonRS\settings.ini — or, for the portable version
//! (a "jonsbo-d34-rs.portable" file next to the exe), in settings.ini next to the exe.
//! Autostart goes through Task Scheduler.

use crate::{strings, win};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
pub struct Data {
    /// Selected sensor key per metric; empty = automatic.
    pub sensors: [String; 4],
    pub fahrenheit: bool,
    pub screen_on: bool,
    pub autostart: bool,
    /// The exe the logon task was last pointed at; the task is re-registered only when this changes.
    pub autostart_exe: String,
    pub dark: bool,
    pub lang: u8,
    /// How often the sensors are read, one of REFRESH_CHOICES.
    pub refresh_ms: u32,
    pub first_run: bool,
}

/// Sensor refresh intervals offered in the tray menu. The screen itself is fed every 250 ms whatever
/// this is (it blanks after ~1 s without a packet); this only sets how fresh the values are.
pub const REFRESH_CHOICES: [u32; 5] = [250, 500, 1000, 2000, 5000];
pub const DEFAULT_REFRESH_MS: u32 = 1000;

pub struct Settings {
    data: Mutex<Data>,
    saving: Mutex<()>,
}

pub fn dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        if let Some(d) = exe_dir {
            if d.join("jonsbo-d34-rs.portable").exists() {
                return d;
            }
        }
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        appdata.join("JonsboD34MonRS")
    })
}

fn file() -> PathBuf {
    dir().join("settings.ini")
}

impl Settings {
    pub fn load() -> Settings {
        let mut d = Data {
            sensors: Default::default(),
            fahrenheit: false,
            screen_on: true,
            autostart: false,
            autostart_exe: String::new(),
            dark: true,
            lang: strings::system_default(),
            refresh_ms: DEFAULT_REFRESH_MS,
            first_run: false,
        };
        match std::fs::read_to_string(file()) {
            Ok(text) => {
                for line in text.lines() {
                    let Some((key, value)) = line.split_once('=') else { continue };
                    let (key, value) = (key.trim(), value.trim());
                    match key {
                        "CpuTemp" => d.sensors[0] = value.into(),
                        "GpuTemp" => d.sensors[1] = value.into(),
                        "CpuUsage" => d.sensors[2] = value.into(),
                        "CpuFreq" => d.sensors[3] = value.into(),
                        "Fahrenheit" => d.fahrenheit = value == "1",
                        "ScreenOn" => d.screen_on = value != "0",
                        "Autostart" => d.autostart = value == "1",
                        "AutostartExe" => d.autostart_exe = value.into(),
                        "Theme" => d.dark = value != "light",
                        "Language" => d.lang = strings::from_code(value),
                        "RefreshMs" => {
                            d.refresh_ms = value.parse().ok().filter(|v| REFRESH_CHOICES.contains(v)).unwrap_or(DEFAULT_REFRESH_MS)
                        }
                        _ => {}
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => d.first_run = true,
            Err(_) => {}
        }
        Settings { data: Mutex::new(d), saving: Mutex::new(()) }
    }

    pub fn get(&self) -> Data {
        self.data.lock().unwrap().clone()
    }

    /// Changes the settings and saves them.
    pub fn update(&self, f: impl FnOnce(&mut Data)) {
        f(&mut self.data.lock().unwrap());
        self.save();
    }

    /// Thread-safe: the autostart check saves from another thread.
    pub fn save(&self) {
        let _guard = self.saving.lock().unwrap();
        let d = self.get();
        let text = format!(
            "CpuTemp={}\nGpuTemp={}\nCpuUsage={}\nCpuFreq={}\nFahrenheit={}\nScreenOn={}\nAutostart={}\nAutostartExe={}\nTheme={}\nLanguage={}\nRefreshMs={}\n",
            d.sensors[0],
            d.sensors[1],
            d.sensors[2],
            d.sensors[3],
            d.fahrenheit as u8,
            d.screen_on as u8,
            d.autostart as u8,
            d.autostart_exe,
            if d.dark { "dark" } else { "light" },
            strings::code(d.lang),
            d.refresh_ms
        );
        // Write a temp file and swap it in, so a crash or power loss mid-write can't leave an empty ini.
        let _ = std::fs::create_dir_all(dir());
        let temp = dir().join("settings.ini.tmp");
        if std::fs::write(&temp, text).is_ok() {
            let _ = std::fs::rename(&temp, file());
        }
    }
}

/// Autostart through Task Scheduler: the app needs admin rights (PawnIO driver), and a task with
/// "highest privileges" starts it at logon without a UAC prompt. No time limit, runs on battery.
pub mod autostart {
    use super::*;
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    const TASK_NAME: &str = "JonsboD34MonRS";

    pub fn set(enable: bool) -> Result<(), String> {
        if !enable {
            return match schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]) {
                Ok(()) => Ok(()),
                Err(_) if !exists() => Ok(()),
                Err(e) => Err(e),
            };
        }
        let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
        let exe = win::exe_path();
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>{u}</UserId><Delay>PT5S</Delay></LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{u}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>6</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec><Command>{e}</Command></Exec>
  </Actions>
</Task>
"#,
            u = escape(&user),
            e = escape(&exe)
        );
        let file = std::env::temp_dir().join(format!("JonsboD34MonRS-task-{}-{}.xml", std::process::id(), win::tick_ms()));
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(xml.encode_utf16().flat_map(|c| c.to_le_bytes()));
        let result = (|| {
            std::fs::write(&file, &bytes).map_err(|e| e.to_string())?;
            schtasks(&["/Create", "/TN", TASK_NAME, "/XML", &file.to_string_lossy(), "/F"])?;
            // schtasks imports that file with full rights: a file swapped on its way in would install someone
            // else's task. So look at what the scheduler actually stored, and undo it if it isn't ours.
            match runs_this_exe() {
                Ok(()) => Ok(()),
                Err(e) => {
                    let _ = schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]);
                    Err(e)
                }
            }
        })();
        let _ = std::fs::remove_file(&file);
        result
    }

    pub fn exists() -> bool {
        schtasks(&["/Query", "/TN", TASK_NAME]).is_ok()
    }

    /// Reads the stored task and checks that its single action runs this exe.
    fn runs_this_exe() -> Result<(), String> {
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let path = PathBuf::from(windir).join("System32").join("Tasks").join(TASK_NAME);
        let raw = std::fs::read(&path).map_err(|e| e.to_string())?;
        let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let text = String::from_utf16_lossy(&units);
        let commands: Vec<&str> = text.split("<Command>").skip(1).filter_map(|s| s.split_once("</Command>").map(|(c, _)| c)).collect();
        if commands.len() != 1 {
            return Err(format!("the task has {} actions", commands.len()));
        }
        let exe = unescape(commands[0]);
        if exe.eq_ignore_ascii_case(&win::exe_path()) {
            Ok(())
        } else {
            Err(format!("the task runs \"{exe}\""))
        }
    }

    fn schtasks(args: &[&str]) -> Result<(), String> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let exe = PathBuf::from(windir).join("System32").join("schtasks.exe");
        // Only stderr is read (that's where the error text goes), on its own thread so the timeout applies.
        let mut child = Command::new(exe)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut stderr = child.stderr.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut s = Vec::new();
            let _ = stderr.read_to_end(&mut s);
            String::from_utf8_lossy(&s).trim().to_string()
        });
        let start = win::tick_ms();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let err = reader.join().unwrap_or_default();
                    return if status.success() { Ok(()) } else { Err(err) };
                }
                Ok(None) if win::tick_ms() - start > 10_000 => {
                    let _ = child.kill();
                    return Err("schtasks.exe: timeout".into());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(30)),
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    fn escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
    }

    fn unescape(s: &str) -> String {
        s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
    }
}
