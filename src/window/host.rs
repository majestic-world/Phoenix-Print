//! The driver retains resources after device shutdown. Run WGC in a short-lived
//! copy of this binary without a tray, message hooks or clipboard access. Only
//! the anonymous pipes inherited from the resident process transport pixels.
use super::{Capture, Target};
use phoenix_print::Frame;
use std::{
    env,
    io::{self, Read, Write},
    os::windows::io::AsRawHandle,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
use windows_sys::Win32::{Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject};

const MODE: &str = "--graphics-worker";

pub struct Host(Child);
impl Host {
    pub fn start() -> io::Result<Self> {
        let child = Command::new(env::current_exe()?)
            .arg(MODE)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        Ok(Self(child))
    }

    pub fn capture(&mut self, target: Target) -> io::Result<Frame> {
        let child = &mut self.0;
        let mut requests = child.stdin.take().unwrap();
        let mut reader = child.stdout.take().unwrap();
        // FrameArrived has its own timeout, but the driver may stall before
        // starting a session or mapping its texture. Killing our child closes
        // both pipe ends and releases the blocked read or write.
        let result = thread::scope(|scope| {
            let (done, wait) = mpsc::channel::<()>();
            let timer = scope.spawn(move || {
                if matches!(
                    wait.recv_timeout(Duration::from_secs(2)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    let _ = child.kill();
                    return true;
                }
                false
            });
            let result = Self::exchange(&mut requests, &mut reader, target);
            drop(done);
            if timer.join().unwrap() {
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "A captura da janela excedeu o prazo.",
                ))
            } else {
                result
            }
        });
        self.0.stdin = Some(requests);
        self.0.stdout = Some(reader);
        result
    }

    fn exchange(
        requests: &mut ChildStdin,
        reader: &mut ChildStdout,
        target: Target,
    ) -> io::Result<Frame> {
        requests.write_all(&target.id.to_le_bytes())?;
        requests.write_all(&target.thread.to_le_bytes())?;
        requests.write_all(&target.process.to_le_bytes())?;
        let width = read_u32(reader)?;
        let height = read_u32(reader)?;
        if width == 0 {
            let mut reason = String::new();
            reader.take(height as u64).read_to_string(&mut reason)?;
            return Err(io::Error::other(reason));
        }
        let mut image = Frame::blank(width, height);
        reader.read_exact(image.pixels_mut().as_flattened_mut())?;
        Ok(image)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // Closing stdin ends the request loop; don't wait for a driver on the UI thread.
        self.0.stdin.take();
        if unsafe { WaitForSingleObject(self.0.as_raw_handle(), 300) } == WAIT_TIMEOUT {
            let _ = self.0.kill();
        }
    }
}

fn read_u32(reader: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

pub fn is_worker() -> bool {
    env::args_os().nth(1).is_some_and(|arg| arg == MODE)
}

pub fn serve() -> io::Result<()> {
    let mut requests = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut hw = [0; size_of::<isize>()];
    let device = Capture::new();
    while requests.read_exact(&mut hw).is_ok() {
        let target = Target {
            id: isize::from_le_bytes(hw),
            thread: read_u32(&mut requests)?,
            process: read_u32(&mut requests)?,
        };
        match device
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|gpu| gpu.capture(target))
        {
            Ok(image) => {
                output.write_all(&image.width.to_le_bytes())?;
                output.write_all(&image.height.to_le_bytes())?;
                output.write_all(image.pixels().as_flattened())?;
            }
            Err(err) => {
                let reason = err.to_string();
                output.write_all(&0u32.to_le_bytes())?;
                output.write_all(&(reason.len() as u32).to_le_bytes())?;
                output.write_all(reason.as_bytes())?;
            }
        }
        output.flush()?;
    }
    Ok(())
}
