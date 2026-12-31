use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rama_core::{graceful::WeakScope, service::service_fn};
use rama_tcp::{TcpStream, server::TcpListener};
use tokio::{io::copy_bidirectional, sync::Semaphore};

pub fn serve(bind: SocketAddr, upstream: SocketAddr) -> Result<(), Box<dyn std::error::Error>> {
    if upstream.ip().is_unspecified() || upstream.port() == 0 || bind == upstream {
        return Err("Invalid TCP proxy upstream".into());
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let limit = Arc::new(Semaphore::new(256));
            let listener = TcpListener::bind_address(bind, WeakScope::detached())
                .await
                .map_err(std::io::Error::other)?;
            listener
                .serve(service_fn(move |mut client: TcpStream| {
                    let limit = Arc::clone(&limit);
                    async move {
                        let _permit = limit.try_acquire().map_err(std::io::Error::other)?;
                        let mut backend = tokio::time::timeout(
                            Duration::from_secs(5),
                            tokio::net::TcpStream::connect(upstream),
                        )
                        .await??;
                        tokio::time::timeout(
                            Duration::from_secs(300),
                            copy_bidirectional(&mut client, &mut backend),
                        )
                        .await??;
                        Ok::<(), std::io::Error>(())
                    }
                }))
                .await;
            Ok(())
        })
}
