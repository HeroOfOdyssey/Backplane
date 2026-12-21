//! A viewer may supplement direct ICE candidates with a local TURN account.
//! The account never enters hub signalling. The worker uses a bounded packet
//! queue and does not block the direct ICE checks while allocating a relay.
use anyhow::{anyhow, ensure, Result};
use std::{
    net::SocketAddr,
    sync::{mpsc, Arc},
    time::Duration,
};
use tokio::{
    net::{TcpStream, UdpSocket},
    sync::mpsc as queue,
    time::timeout,
};
use tokio_rustls::{
    rustls::{self, ClientConfig, RootCertStore},
    TlsConnector,
};
use turn::{
    client::{Client, ClientConfig as TurnConfig},
    stream::stream_conn,
};
use webrtc_util::Conn;

type Packet = (Vec<u8>, SocketAddr);

struct Server {
    host: String,
    port: u16,
    tcp: bool,
    tls: bool,
}

impl Server {
    fn parse(url: &str) -> Result<Self> {
        let (scheme, authority) = url
            .split_once(':')
            .ok_or_else(|| anyhow!("Missing scheme"))?;
        ensure!(matches!(scheme, "turn" | "turns"));
        let tls = scheme == "turns";
        let uri = url::Url::parse(&format!("https://{}", authority.trim_start_matches("//")))?;
        ensure!(
            uri.username().is_empty()
                && uri.password().is_none()
                && uri.fragment().is_none()
                && uri.path() == "/"
        );
        let tcp = match uri.query() {
            Some("transport=tcp") => true,
            Some("transport=udp") if !tls => false,
            None => tls,
            _ => return Err(anyhow!("Invalid transport")),
        };
        let host = uri
            .host_str()
            .ok_or_else(|| anyhow!("Missing host"))?
            .trim_matches(['[', ']'])
            .to_owned();
        // Preserve explicitly configured 443 (normalized away for https URLs).
        let port = if authority.split('?').next().unwrap().ends_with(":443") {
            443
        } else {
            uri.port().unwrap_or(if tls { 5349 } else { 3478 })
        };
        Ok(Self {
            host,
            port,
            tcp,
            tls,
        })
    }

    async fn open(self) -> Result<(SocketAddr, SocketAddr, Arc<dyn Conn + Send + Sync>)> {
        let address = (self.host.as_str(), self.port);
        if !self.tcp {
            let remote = tokio::net::lookup_host(address)
                .await?
                .next()
                .ok_or_else(|| anyhow!("No TURN address"))?;
            let socket = UdpSocket::bind((super::route_to(remote)?, 0)).await?;
            socket.connect(remote).await?;
            return Ok((socket.local_addr()?, remote, Arc::new(socket)));
        }
        let socket = TcpStream::connect(address).await?;
        socket.set_nodelay(true)?;
        let (local, remote) = (socket.local_addr()?, socket.peer_addr()?);
        let conn = if self.tls {
            let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let config = ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
            let stream = TlsConnector::from(Arc::new(config))
                .connect(self.host.try_into()?, socket)
                .await?;
            stream_conn(stream, local, remote)
        } else {
            stream_conn(socket, local, remote)
        };
        Ok((local, remote, conn))
    }
}

pub(super) struct Relay {
    ready: mpsc::Receiver<(SocketAddr, SocketAddr)>,
    incoming: mpsc::Receiver<Packet>,
    outgoing: queue::Sender<Packet>,
    pub address: Option<SocketAddr>,
}

impl Relay {
    pub fn configured() -> Option<Self> {
        let url = std::env::var("BACKPLANE_TURN_URL").ok()?;
        let server = Server::parse(&url).ok()?;
        let username = std::env::var("BACKPLANE_TURN_USERNAME").ok()?;
        let password = std::env::var("BACKPLANE_TURN_CREDENTIAL").ok()?;
        if username.is_empty() || password.is_empty() {
            return None;
        }
        let (send, ready) = mpsc::sync_channel(1);
        let (incoming_tx, incoming) = mpsc::sync_channel(128);
        let (outgoing, outgoing_rx) = queue::channel(64);
        std::thread::Builder::new()
            .name("video-turn".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                let _ = runtime.block_on(run(
                    server,
                    username,
                    password,
                    send,
                    incoming_tx,
                    outgoing_rx,
                ));
                runtime.shutdown_timeout(Duration::from_millis(100));
            })
            .ok()?;
        Some(Self {
            ready,
            incoming,
            outgoing,
            address: None,
        })
    }

    pub fn candidate(&mut self) -> Option<str0m::Candidate> {
        let (addr, local) = self.ready.try_recv().ok()?;
        let candidate = str0m::Candidate::relayed(addr, local, "udp").ok()?;
        self.address = Some(addr);
        Some(candidate)
    }

    pub fn send(&self, packet: &[u8], destination: SocketAddr) {
        let _ = self.outgoing.try_send((packet.to_vec(), destination));
    }

    pub fn receive(&self) -> Option<(Vec<u8>, SocketAddr, SocketAddr)> {
        let address = self.address?;
        let (bytes, source) = self.incoming.try_recv().ok()?;
        Some((bytes, source, address))
    }
}

async fn run(
    server: Server,
    username: String,
    password: String,
    ready: mpsc::SyncSender<(SocketAddr, SocketAddr)>,
    incoming: mpsc::SyncSender<Packet>,
    mut outgoing: queue::Receiver<Packet>,
) -> Result<()> {
    let (client, relay, local) = timeout(Duration::from_millis(2500), async {
        let (local, remote, conn) = server.open().await?;
        let client = Client::new(TurnConfig {
            stun_serv_addr: String::new(),
            turn_serv_addr: remote.to_string(),
            username,
            password,
            realm: String::new(),
            software: String::new(),
            rto_in_ms: 200,
            conn,
            vnet: None,
        })
        .await?;
        client.listen().await?;
        let relay = client.allocate().await?;
        Ok::<_, anyhow::Error>((client, relay, local))
    })
    .await??;
    ready.send((relay.local_addr()?, local))?;
    let mut buffer = [0; 2048];
    loop {
        tokio::select! {
            outgoing=outgoing.recv()=>{
                let Some((bytes,destination))=outgoing else {break};
                if timeout(Duration::from_secs(1),relay.send_to(&bytes,destination)).await.is_err(){break}
            },
            packet=relay.recv_from(&mut buffer)=>{
                let Ok((n,source))=packet else {break};
                let _=incoming.try_send((buffer[..n].to_vec(),source));
            },
        }
    }
    let _ = timeout(Duration::from_millis(250), relay.close()).await;
    client.close().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_turn_transports_without_inline_credentials() {
        let server = Server::parse("turn:127.0.0.1:3481?transport=tcp").unwrap();
        assert_eq!(server.port, 3481);
        assert!(server.tcp && !server.tls);
        let server = Server::parse("turns:relay.example:443").unwrap();
        assert!(server.tcp && server.tls);
        assert_eq!(server.port, 443);
        assert!(Server::parse("turns:relay.example?transport=udp").is_err());
        assert!(Server::parse("turn:account:password@relay.example").is_err());
    }
}
