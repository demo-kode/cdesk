use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU16, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use sysinfo::System;

pub struct Sampler {
    pub rx: Receiver<(u64, u64, Option<u64>)>,
    gpu: Option<Child>,
}
impl Drop for Sampler {
    fn drop(&mut self) {
        if let Some(p) = &mut self.gpu {
            let _ = p.kill();
            let _ = p.wait();
        }
    }
}
impl Sampler {
    pub fn start() -> Self {
        let value = Arc::new(AtomicU16::new(101));
        let v = value.clone();
        let mut gpu = Command::new("nvidia-smi")
            .args([
                "--query-gpu=utilization.gpu",
                "--format=csv,noheader,nounits",
                "-l",
                "2",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        if let Some(c) = &mut gpu {
            let out = c.stdout.take().unwrap();
            thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if let Ok(n) = line.trim().parse() {
                        v.store(n, Ordering::Relaxed)
                    }
                }
                v.store(101, Ordering::Relaxed)
            });
        }
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut sys = System::new();
            sys.refresh_cpu_usage();
            thread::sleep(Duration::from_millis(300));
            loop {
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                let n = value.load(Ordering::Relaxed);
                let busy = if n <= 100 {
                    Some(n as u64)
                } else {
                    (0..8)
                        .filter_map(|i| {
                            std::fs::read_to_string(format!(
                                "/sys/class/drm/card{i}/device/gpu_busy_percent"
                            ))
                            .ok()?
                            .trim()
                            .parse::<u64>()
                            .ok()
                        })
                        .max()
                };
                if tx
                    .send((
                        sys.global_cpu_usage().round() as u64,
                        100 * sys.used_memory() / sys.total_memory().max(1),
                        busy,
                    ))
                    .is_err()
                {
                    break;
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
        Self { rx, gpu }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct WeeklyUsage {
    percent: u8,
    reset: Option<u64>,
    pub(crate) observed: Instant,
}
impl WeeklyUsage {
    pub fn new(percent: f64, reset: Option<u64>) -> Option<Self> {
        if !percent.is_finite() || percent < 0.0 {
            return None;
        }
        Some(Self {
            percent: percent.round().min(100.0) as u8,
            reset,
            observed: Instant::now(),
        })
    }

    pub fn used(self) -> Option<u8> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        self.reset
            .is_none_or(|end| now < end)
            .then_some(self.percent)
    }
}

#[derive(Default)]
pub struct Graphs {
    pub history: [[u64; 8]; 3],
    pub gpu: bool,
}
impl Graphs {
    pub fn update(&mut self, (cpu, mem, gpu): (u64, u64, Option<u64>)) {
        self.gpu = gpu.is_some();
        for (series, value) in self.history.iter_mut().zip([cpu, mem, gpu.unwrap_or(0)]) {
            series.rotate_left(1);
            series[7] = value;
        }
    }
    pub fn wave(&self, i: usize, n: usize) -> String {
        let scale = 100;
        self.history[i][8 - n.min(8)..]
            .iter()
            .map(|v| {
                ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']
                    [(v.saturating_mul(7) / scale).min(7) as usize]
            })
            .collect()
    }
}
#[cfg(windows)]
pub fn zoom(plus: bool) -> bool {
    use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};
    // Only target the foreground terminal titled by this process.
    unsafe {
        let window = GetForegroundWindow();
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(window, buf.as_mut_ptr(), 256);
        if n <= 0
            || !String::from_utf16_lossy(&buf[..n as usize])
                .to_lowercase()
                .contains("cdesk")
        {
            return false;
        }
        let key = if plus { VK_ADD } else { VK_SUBTRACT };
        let events = [
            (VK_CONTROL, 0),
            (key, 0),
            (key, KEYEVENTF_KEYUP),
            (VK_CONTROL, KEYEVENTF_KEYUP),
        ]
        .map(|(vk, flags)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        });
        window == GetForegroundWindow()
            && SendInput(4, events.as_ptr(), std::mem::size_of::<INPUT>() as i32) == 4
    }
}
#[cfg(not(windows))]
pub fn zoom(_: bool) -> bool {
    false
}
