use futures::future::BoxFuture;
use libp2p::{
    core::{
        muxing::StreamMuxerBox,
        transport::{Boxed, DialOpts, ListenerId, TransportError, TransportEvent},
        upgrade::Version,
    },
    identity::Keypair,
    multiaddr::Protocol,
    noise, tcp, websocket, yamux, Multiaddr, PeerId, Transport,
};
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

type Tcp = tcp::tokio::Transport;

// Android resolves names through its network service. WebSocket still sees the original
// DNS name for the Host header and WSS certificate checks.
struct AndroidTcp(Tcp);

pub(super) fn websocket(
    key: &Keypair,
) -> Result<Boxed<(PeerId, StreamMuxerBox)>, Box<dyn std::error::Error + Send + Sync>> {
    Ok(
        websocket::Config::new(AndroidTcp(Tcp::new(tcp::Config::default())))
            .upgrade(Version::V1Lazy)
            .authenticate(noise::Config::new(key)?)
            .multiplex(yamux::Config::default())
            .map(|(peer, muxer), _| (peer, StreamMuxerBox::new(muxer)))
            .boxed(),
    )
}

impl Transport for AndroidTcp {
    type Output = <Tcp as Transport>::Output;
    type Error = io::Error;
    type Dial = BoxFuture<'static, Result<Self::Output, Self::Error>>;
    type ListenerUpgrade = <Tcp as Transport>::ListenerUpgrade;

    fn listen_on(
        &mut self,
        id: ListenerId,
        addr: Multiaddr,
    ) -> Result<(), TransportError<Self::Error>> {
        self.0.listen_on(id, addr)
    }

    fn remove_listener(&mut self, id: ListenerId) -> bool {
        self.0.remove_listener(id)
    }

    fn dial(
        &mut self,
        addr: Multiaddr,
        opts: DialOpts,
    ) -> Result<Self::Dial, TransportError<Self::Error>> {
        let mut parts = addr.iter();
        let Some(Protocol::Dns(host)) = parts.next() else {
            return self
                .0
                .dial(addr, opts)
                .map(|dial| Box::pin(dial) as Self::Dial);
        };
        let Some(Protocol::Tcp(port)) = parts.next() else {
            return Err(TransportError::MultiaddrNotSupported(addr));
        };
        let host = host.into_owned();
        let suffix: Multiaddr = parts.collect();
        Ok(Box::pin(async move {
            let mut tcp = Tcp::new(tcp::Config::default());
            let mut failure = io::Error::new(
                io::ErrorKind::NotFound,
                "Relay hostname has no usable address",
            );
            for socket in tokio::net::lookup_host((host.as_str(), port)).await? {
                let mut addr = Multiaddr::from(socket.ip()).with(Protocol::Tcp(port));
                for part in suffix.iter() {
                    addr.push(part);
                }
                let Ok(dial) = tcp.dial(addr, opts) else {
                    continue;
                };
                match tokio::time::timeout(Duration::from_secs(3), dial).await {
                    Ok(Ok(stream)) => return Ok(stream),
                    Ok(Err(error)) => failure = error,
                    Err(_) => {
                        failure =
                            io::Error::new(io::ErrorKind::TimedOut, "Relay address did not respond")
                    }
                }
            }
            Err(failure)
        }))
    }

    fn poll(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<TransportEvent<Self::ListenerUpgrade, Self::Error>> {
        Pin::new(&mut self.get_mut().0).poll(cx)
    }
}
