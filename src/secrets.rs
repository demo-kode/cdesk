use crate::data::Provider;
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::path::Path;
pub fn key_id(p: &Provider) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!("{}\0{}\0{}\0{}", p.cli, p.url, p.claude, p.key_env))
    )
}
#[cfg(windows)]
fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into()?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // DPAPI allocates the output for this user. Copy it before returning the allocation.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(bytes)
    }
}
pub fn store(home: &Path, p: &Provider, key: &str) -> Result<()> {
    ensure!(
        !p.url.is_empty() && !key.trim().is_empty() && !key.contains(['\n', '\r']),
        "Enter an API key for an API connection"
    );
    let id = key_id(p);
    #[cfg(windows)]
    {
        let blob = protect(key.as_bytes(), true)?;
        crate::data::save(&home.join(format!("{id}.secret")), &blob)?;
    }
    #[cfg(not(windows))]
    {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let _ = home;
        let mut child = Command::new("secret-tool")
            .args(["store", "--label=cdesk", "cdesk", &id])
            .stdin(Stdio::piped())
            .spawn()?;
        child.stdin.take().unwrap().write_all(key.as_bytes())?;
        ensure!(
            child.wait()?.success(),
            "Secret Service declined to store this key"
        );
    }
    Ok(())
}
pub fn load(home: &Path, p: &Provider) -> Result<String> {
    if p.url.is_empty() {
        return Ok(String::new());
    }
    let id = key_id(p);
    #[cfg(windows)]
    {
        let path = home.join(format!("{id}.secret"));
        if path.exists() {
            let blob: Vec<u8> = crate::data::read(&path)?;
            return Ok(String::from_utf8(protect(&blob, false)?)?);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = home;
        if let Ok(output) = std::process::Command::new("secret-tool")
            .args(["lookup", "cdesk", &id])
            .output()
            && output.status.success()
        {
            return Ok(String::from_utf8(output.stdout)?.trim_end().into());
        }
    }
    if p.key_env.is_empty() {
        return Ok(String::new());
    }
    let key = std::env::var(&p.key_env).unwrap_or_default();
    ensure!(
        !key.is_empty(),
        "Set {} or save a key in Connections",
        p.key_env
    );
    Ok(key)
}
