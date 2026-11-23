#[cfg(unix)]
pub use unix::{bind, connect, welcome, Listener, Stream};
#[cfg(windows)]
pub use windows::{bind, connect, welcome, Listener, Stream};

use std::path::{Path, PathBuf};

fn staging(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!("{name}.{}", std::process::id()))
}

#[cfg(unix)]
mod unix {
    use super::staging;
    use std::fs;
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    pub type Listener = std::os::unix::net::UnixListener;
    pub type Stream = std::os::unix::net::UnixStream;

    pub fn bind(path: &Path) -> io::Result<Listener> {
        let staged = staging(path);
        let _ = fs::remove_file(&staged);
        let listener = Listener::bind(&staged)?;
        let bound = fs::set_permissions(&staged, fs::Permissions::from_mode(0o600))
            .and_then(|()| fs::rename(&staged, path));
        if let Err(error) = bound {
            let _ = fs::remove_file(&staged);
            return Err(error);
        }
        Ok(listener)
    }

    pub fn connect(path: &Path) -> io::Result<Stream> {
        Stream::connect(path)
    }

    pub fn welcome(_stream: &mut Stream, _path: &Path) -> bool {
        true
    }
}

#[cfg(windows)]
mod windows {
    use super::staging;
    use crate::fetch;
    use std::collections::hash_map::RandomState;
    use std::fs;
    use std::hash::BuildHasher;
    use std::io::{self, Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
    use std::path::Path;
    use std::time::Duration;

    pub type Listener = TcpListener;
    pub type Stream = TcpStream;

    const CONNECT: Duration = Duration::from_millis(300);
    const WELCOME: Duration = Duration::from_secs(2);
    const ACCEPTED: &[u8] = b"espx hub\n";
    const TOKEN_LENGTH: usize = 64;

    fn token() -> String {
        let mut seed = Vec::new();
        for index in 0..8u64 {
            seed.extend(RandomState::new().hash_one(index).to_le_bytes());
        }
        fetch::sha256_bytes(&seed)
    }

    fn address(path: &Path) -> io::Result<(SocketAddr, String)> {
        let text = fs::read_to_string(path)?;
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "not a hub address");
        let (port, token) = text.trim().split_once(' ').ok_or_else(invalid)?;
        let port: u16 = port.parse().map_err(|_| invalid())?;
        if token.len() != TOKEN_LENGTH {
            return Err(invalid());
        }
        let address = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
        Ok((address, token.to_string()))
    }

    pub fn bind(path: &Path) -> io::Result<Listener> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let staged = staging(path);
        let written = fs::write(&staged, format!("{port} {}\n", token()))
            .and_then(|()| fs::rename(&staged, path));
        if let Err(error) = written {
            let _ = fs::remove_file(&staged);
            return Err(error);
        }
        Ok(listener)
    }

    pub fn connect(path: &Path) -> io::Result<Stream> {
        let (address, token) = address(path)?;
        let mut stream = TcpStream::connect_timeout(&address, CONNECT)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(WELCOME))?;
        stream.write_all(token.as_bytes())?;
        let mut answer = [0u8; ACCEPTED.len()];
        stream.read_exact(&mut answer)?;
        if answer != ACCEPTED {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "another program answers on the hub's port",
            ));
        }
        stream.set_read_timeout(None)?;
        Ok(stream)
    }

    fn check(stream: &mut Stream, path: &Path) -> io::Result<bool> {
        let (_, token) = address(path)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(WELCOME))?;
        let mut offered = [0u8; TOKEN_LENGTH];
        stream.read_exact(&mut offered)?;
        let differing = offered
            .iter()
            .zip(token.as_bytes())
            .fold(0, |differing, (a, b)| differing | (a ^ b));
        if differing != 0 {
            return Ok(false);
        }
        stream.write_all(ACCEPTED)?;
        stream.set_read_timeout(None)?;
        Ok(true)
    }

    pub fn welcome(stream: &mut Stream, path: &Path) -> bool {
        check(stream, path).unwrap_or(false)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn scratch(name: &str) -> std::path::PathBuf {
            std::env::temp_dir().join(format!("espx-socket-{name}-{}", std::process::id()))
        }

        #[test]
        fn only_a_client_that_read_the_file_is_let_in() {
            let path = scratch("token");
            let listener = bind(&path).unwrap();
            let serving = path.clone();
            let server = std::thread::spawn(move || {
                (0..2)
                    .map(|_| {
                        let (mut stream, _) = listener.accept().unwrap();
                        welcome(&mut stream, &serving)
                    })
                    .collect::<Vec<bool>>()
            });
            assert!(connect(&path).is_ok());
            let (address, _) = address(&path).unwrap();
            let mut stranger = TcpStream::connect(address).unwrap();
            stranger.write_all(&[b'0'; TOKEN_LENGTH]).unwrap();
            let mut answer = [0u8; 1];
            assert!(!matches!(stranger.read(&mut answer), Ok(1)));
            assert_eq!(server.join().unwrap(), [true, false]);
            let _ = fs::remove_file(&path);
        }

        #[test]
        fn a_stale_file_fails_quickly_and_tokens_differ() {
            let path = scratch("stale");
            drop(bind(&path).unwrap());
            let started = std::time::Instant::now();
            assert!(connect(&path).is_err());
            assert!(started.elapsed() < Duration::from_secs(2));
            assert_ne!(token(), token());
            fs::write(&path, "nonsense").unwrap();
            assert!(connect(&path).is_err());
            let _ = fs::remove_file(&path);
        }
    }
}
