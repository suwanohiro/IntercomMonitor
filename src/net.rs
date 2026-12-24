use crate::protocol::{read_caps, read_frame, Caps, Frame};
use std::{
    io::{self, Write},
    net::{Shutdown, TcpListener, TcpStream, UdpSocket},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

pub enum Event {
    Connected(Caps),
    Disconnected(String),
}

pub struct Network {
    pub events: Receiver<Event>,
    pub frames: Arc<Mutex<Option<Frame>>>,
    pub commands: Sender<String>,
}

pub fn start(discovery_port: u16, stream_port: u16) -> io::Result<Network> {
    let udp = UdpSocket::bind(("0.0.0.0", discovery_port))?;
    let tcp = TcpListener::bind(("0.0.0.0", stream_port))?;
    let (events_tx, events) = mpsc::channel();
    let frames = Arc::new(Mutex::new(None));
    let frames_tx = frames.clone();
    let (commands, mut commands_rx) = mpsc::channel::<String>();
    let udp_events = events_tx.clone();
    thread::spawn(move || {
        let mut buffer = [0; 128];
        loop {
            match udp.recv_from(&mut buffer) {
                Ok((len, peer)) if &buffer[..len] == b"INTERCOM_HELLO" => {
                    if let Err(e) =
                        udp.send_to(format!("INTERCOM_ACK {stream_port}").as_bytes(), peer)
                    {
                        let _ = udp_events.send(Event::Disconnected(format!("UDP: {e}")));
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    let _ = udp_events.send(Event::Disconnected(format!("UDP: {e}")));
                    break;
                }
            }
        }
    });
    thread::spawn(move || loop {
        match tcp.accept() {
            Ok((stream, _)) => {
                while commands_rx.try_recv().is_ok() {}
                let result = serve(stream, &events_tx, &frames_tx, &mut commands_rx);
                let _ = events_tx.send(Event::Disconnected(match result {
                    Ok(()) => "切断されました".into(),
                    Err(e) => format!("接続エラー: {e}"),
                }));
            }
            Err(e) => {
                let _ = events_tx.send(Event::Disconnected(format!("TCP: {e}")));
                break;
            }
        }
    });
    Ok(Network {
        events,
        frames,
        commands,
    })
}

pub fn offline() -> Network {
    let (_, events) = mpsc::channel();
    let (commands, _) = mpsc::channel();
    Network {
        events,
        frames: Arc::new(Mutex::new(None)),
        commands,
    }
}

fn serve(
    mut stream: TcpStream,
    events: &Sender<Event>,
    frames: &Mutex<Option<Frame>>,
    commands: &mut Receiver<String>,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let caps = read_caps(&mut stream)?;
    stream.set_read_timeout(None)?;
    events
        .send(Event::Connected(caps))
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "UI closed"))?;
    let mut writer = stream.try_clone()?;
    writer.set_write_timeout(Some(Duration::from_secs(5)))?;
    let active = Arc::new(AtomicBool::new(true));
    thread::scope(|scope| {
        let active_writer = active.clone();
        scope.spawn(move || {
            while active_writer.load(Ordering::Relaxed) {
                match commands.recv_timeout(Duration::from_millis(100)) {
                    Ok(line) => {
                        if writer.write_all(line.as_bytes()).is_err() {
                            let _ = writer.shutdown(Shutdown::Both);
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        let result = loop {
            match read_frame(&mut stream) {
                Ok(frame) => match frames.lock() {
                    Ok(mut latest) => *latest = Some(frame),
                    Err(_) => break Err(io::Error::other("frame buffer lock poisoned")),
                },
                Err(e) => break Err(e),
            }
        };
        active.store(false, Ordering::Relaxed);
        let _ = stream.shutdown(Shutdown::Both);
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::{TcpStream, UdpSocket},
    };

    #[test]
    fn discovery_advertises_configured_stream_port() {
        let udp_reservation = UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_port = udp_reservation.local_addr().unwrap().port();
        let tcp_reservation = TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp_port = tcp_reservation.local_addr().unwrap().port();
        drop(udp_reservation);
        drop(tcp_reservation);
        let _network = start(udp_port, tcp_port).unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        client
            .send_to(b"INTERCOM_HELLO", ("127.0.0.1", udp_port))
            .unwrap();
        let mut reply = [0; 128];
        let (size, _) = client.recv_from(&mut reply).unwrap();
        assert_eq!(
            &reply[..size],
            format!("INTERCOM_ACK {tcp_port}").as_bytes()
        );
        TcpStream::connect(("127.0.0.1", tcp_port)).unwrap();
    }

    #[test]
    fn handshake_commands_and_frames_round_trip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let (server, _) = listener.accept().unwrap();
        let (event_tx, event_rx) = mpsc::channel();
        let (command_tx, mut command_rx) = mpsc::channel();
        let frames = Arc::new(Mutex::new(None));
        let server_frames = frames.clone();
        let worker = thread::spawn(move || {
            let _ = serve(server, &event_tx, &server_frames, &mut command_rx);
        });
        client
            .write_all(b"CAPS SIZES=640x480 MAX_ZOOM=2.0\n")
            .unwrap();
        assert!(matches!(
            event_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Connected(_)
        ));
        command_tx.send("FPS 2\n".into()).unwrap();
        let mut command = [0; 6];
        client.read_exact(&mut command).unwrap();
        assert_eq!(&command, b"FPS 2\n");
        client
            .write_all(&[90, 1, 25, 4, 0, 1, 0, 0, 0, 0, 2, 0xff, 0xd8])
            .unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(frame) = frames.lock().unwrap().take() {
                assert_eq!(frame.jpeg, [0xff, 0xd8]);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(10));
        }
        client.shutdown(Shutdown::Both).unwrap();
        worker.join().unwrap();
    }
}
