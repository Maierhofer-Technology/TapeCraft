//! An isolated, exclusive macOS tape session. Frame API only. No raw CDB or path
//! can be supplied to the helper through the protocol.
use crate::Drive;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

const LIMIT: usize = 524288;
pub struct Session {
    child: Child,
    tx: Option<ChildStdin>,
    rx: ChildStdout,
    _dir: tempfile::TempDir,
}

impl Session {
    pub fn open(drive: &Drive, write: Option<bool>) -> Result<Self, String> {
        if drive.generation != Some(8) || !drive.id.starts_with("ioreg:0x") {
            return Err("Select an LTO-8 drive on this Mac.".into());
        }
        let (dir, mut cmd) = crate::media::helper(
            "transport",
            include_bytes!(concat!(env!("OUT_DIR"), "/transport")),
        )?;
        let mut child = cmd
            .arg(&drive.id)
            .arg(match write {
                None => "read",
                Some(false) => "write-off",
                Some(true) => "write-hardware",
            })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start tape transport: {e}"))?;
        Ok(Self {
            tx: child.stdin.take(),
            rx: child.stdout.take().ok_or("Missing transport pipe")?,
            child,
            _dir: dir,
        })
    }

    fn error(&mut self) -> String {
        self.tx.take();
        let mut note = String::new();
        if let Some(stderr) = self.child.stderr.take() {
            let _ = stderr.take(4096).read_to_string(&mut note);
        }
        let _ = self.child.wait();
        format!(
            "Tape session stopped. {} Check the medium before retrying.",
            note.trim()
        )
    }

    fn request(&mut self, op: u8, payload: &[u8]) -> Result<u32, String> {
        let tx = self.tx.as_mut().ok_or("Closed tape session")?;
        let mut result = [0; 4];
        if tx
            .write_all(&[op])
            .and_then(|_| tx.write_all(&(payload.len() as u32).to_be_bytes()))
            .and_then(|_| tx.write_all(payload))
            .and_then(|_| tx.flush())
            .is_err()
            || self.rx.read_exact(&mut result).is_err()
        {
            return Err(self.error());
        }
        Ok(u32::from_be_bytes(result))
    }

    pub fn next_record(&mut self) -> Result<Vec<u8>, String> {
        let n = self.request(b'R', &[])? as usize;
        if n > LIMIT {
            return Err("Invalid tape record size.".into());
        }
        let mut buf = vec![0; n];
        if self.rx.read_exact(&mut buf).is_err() {
            return Err(self.error());
        }
        Ok(buf)
    }

    pub fn put(&mut self, data: &[u8]) -> Result<(), String> {
        if data.len() > LIMIT || self.request(b'W', data)? != 0 {
            return Err("Invalid write frame.".into());
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), String> {
        if self.request(b'F', &[])? != 0 || !self.child.wait().is_ok_and(|s| s.success()) {
            return Err(self.error());
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // EOF asks the helper to release the device, never to commit pending XML.
        self.tx.take();
        let _ = self.child.wait();
    }
}
