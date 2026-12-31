use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

const MAX_FRAME: u64 = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

fn read_frame(reader: impl Read) -> std::io::Result<String> {
    let mut line = String::new();
    BufReader::new(reader.take(MAX_FRAME + 1)).read_line(&mut line)?;
    if !line.ends_with('\n') || line.len() as u64 > MAX_FRAME {
        return Err(std::io::Error::other("Invalid agent frame"));
    }
    Ok(line)
}

fn handle(stream: &mut UnixStream) -> Result<(), Box<dyn std::error::Error>> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let request: Value = serde_json::from_str(&read_frame(&*stream)?)?;
    let response = match (request["version"].as_u64(), request["op"].as_str()) {
        (Some(1), Some("status")) => json!({
            "version": 1, "id": request["id"], "status": starry_core::collect_status()
        }),
        (Some(1), Some("capabilities")) => json!({
            "version": 1, "id": request["id"], "operations": ["status", "capabilities"]
        }),
        _ => json!({"version": 1, "id": request["id"], "error": "Unsupported agent request"}),
    };
    writeln!(stream, "{response}")?;
    Ok(())
}

pub fn serve(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let parent = path
        .parent()
        .ok_or("Agent socket requires a parent directory")?;
    if std::fs::metadata(parent)?.permissions().mode() & 0o077 != 0 {
        return Err("Agent socket directory must be accessible only to its owner".into());
    }
    if let Ok(metadata) = std::fs::symlink_metadata(path) {
        if !metadata.file_type().is_socket() {
            return Err("Agent socket path is occupied".into());
        }
        match UnixStream::connect(path) {
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                std::fs::remove_file(path)?;
            }
            _ => return Err("Agent socket is already in use".into()),
        }
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    for mut stream in listener.incoming().flatten() {
        if let Err(error) = handle(&mut stream) {
            eprintln!("Agent connection failed: {error}");
        }
    }
    Ok(())
}

pub fn request(path: &Path, operation: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    writeln!(
        stream,
        "{}",
        json!({"version": 1, "id": 1, "op": operation})
    )?;
    let response = read_frame(stream)?;
    let data: Value = serde_json::from_str(&response)?;
    if data["version"] != 1 || data["id"] != 1 || data.get("error").is_some() {
        return Err("Agent did not accept the request".into());
    }
    print!("{response}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_to_capability_requests_over_unix_socket() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        writeln!(
            client,
            "{}",
            json!({"version": 1, "id": "test", "op": "capabilities"})
        )
        .unwrap();
        handle(&mut server).unwrap();
        let response: Value = serde_json::from_str(&read_frame(client).unwrap()).unwrap();
        assert_eq!(response["id"], "test");
        assert_eq!(response["operations"], json!(["status", "capabilities"]));
    }
}
