use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rama_core::{graceful::WeakScope, service::service_fn};
use rama_tcp::{TcpStream, server::TcpListener};
use rama_udp::UdpSocket;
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

pub fn serve_udp(bind: SocketAddr, upstream: SocketAddr) -> Result<(), Box<dyn std::error::Error>> {
    if upstream.ip().is_unspecified() || upstream.port() == 0 || bind == upstream {
        return Err("Invalid UDP proxy upstream".into());
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(relay_udp(bind, upstream))?;
    Ok(())
}

async fn relay_udp(bind: SocketAddr, upstream: SocketAddr) -> std::io::Result<()> {
    use std::collections::HashMap;
    use tokio::sync::mpsc;

    let listener = Arc::new(UdpSocket::bind(bind).await?);
    let mut peers = HashMap::<SocketAddr, mpsc::Sender<Vec<u8>>>::new();
    let mut packet = vec![0; 65535];
    loop {
        let (size, peer) = listener.recv_from(&mut packet).await?;
        if let Some(channel) = peers.get(&peer).filter(|channel| !channel.is_closed()) {
            let _ = channel.try_send(packet[..size].to_vec());
            continue;
        }
        peers.retain(|_, channel| !channel.is_closed());
        if peers.len() >= 128 {
            continue;
        }
        let (sender, receiver) = mpsc::channel(4);
        let _ = sender.try_send(packet[..size].to_vec());
        peers.insert(peer, sender);
        let listener = Arc::clone(&listener);
        tokio::spawn(async move {
            if let Err(error) = relay_peer(listener, peer, upstream, receiver).await {
                eprintln!("UDP session ended: {error}");
            }
        });
    }
}

async fn relay_peer(
    listener: Arc<UdpSocket>,
    peer: SocketAddr,
    upstream: SocketAddr,
    mut requests: tokio::sync::mpsc::Receiver<Vec<u8>>,
) -> std::io::Result<()> {
    let bind = if upstream.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let backend = UdpSocket::bind(bind).await?;
    backend.connect(upstream).await?;
    let mut response = vec![0; 65535];
    loop {
        tokio::select! {
            request = requests.recv() => {
                let Some(request) = request else { break; };
                backend.send(&request).await?;
            }
            received = backend.recv(&mut response) => {
                listener.send_to(&response[..received?], peer).await?;
            }
            () = tokio::time::sleep(Duration::from_secs(30)) => break,
        }
    }
    Ok(())
}
