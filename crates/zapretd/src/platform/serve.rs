//! The request loop shared by every transport: one JSON line in, one out.
use crate::{engine::Engine, operation::OperationManager, service::Daemon};
use anyhow::{Result, bail};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use zapret_core::api::*;

/// Serves one client connection: reads a single command and writes the reply.
pub(crate) async fn client<E, S>(daemon: Arc<Daemon<E>>, stream: S)
where
    E: Engine + 'static,
    S: AsyncRead + AsyncWrite + Unpin,
{
    let outcome = tokio::time::timeout(Duration::from_secs(20), async {
        let mut stream = BufReader::new(stream);
        let mut line = Vec::new();
        loop {
            let buf = stream.fill_buf().await?;
            if buf.is_empty() {
                bail!("Пустой запрос");
            }
            let n = buf
                .iter()
                .position(|b| *b == b'\n')
                .map(|i| i + 1)
                .unwrap_or(buf.len());
            if line.len() + n > zapret_core::ipc::MAX_MESSAGE {
                bail!("Слишком большой запрос");
            }
            line.extend_from_slice(&buf[..n]);
            stream.consume(n);
            if line.last() == Some(&b'\n') {
                break;
            }
        }
        let result = match serde_json::from_slice::<DaemonCommand>(&line) {
            Ok(req) => daemon.dispatch(req).await,
            Err(e) => Err(e.into()),
        };
        let response = ApiResponse::from_result(result);
        let mut data = serde_json::to_vec(&response)?;
        data.push(b'\n');
        stream.get_mut().write_all(&data).await?;
        Ok::<_, anyhow::Error>(())
    })
    .await;
    let _ = outcome;
}

/// Stops background work and the engine when the service is asked to stop.
pub(crate) async fn shutdown<E: Engine + 'static>(
    daemon: &Daemon<E>,
    operations: &OperationManager,
) -> Result<()> {
    operations.cancel();
    // A running app update holds the gate until the installer stops this
    // service, which is happening now: waiting for it would hold the stop
    // until the update gives up.
    let _gate = if operations.app.lock().await.installing {
        None
    } else {
        Some(operations.gate.lock().await)
    };
    daemon.controller.lock().await.stop()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    //! A client that misbehaves gets an error or a closed connection, and the
    //! next client is still served.
    use super::*;
    use crate::engine::EngineState;
    use std::path::Path;
    use tokio::{io::AsyncReadExt, sync::Mutex};

    struct Idle;
    impl Engine for Idle {
        const PLATFORM: &'static str = "test";
        const NAME: &'static str = "idle";
        const CAPABILITIES: Capabilities = Capabilities {
            tcp: true,
            udp: true,
            ipv6: false,
            packet_injection: false,
        };
        async fn start(&mut self, _: &Strategy, _: &Path, _: &Path) -> Result<()> {
            Ok(())
        }
        fn stop(&mut self) -> Result<()> {
            Ok(())
        }
        fn is_ready(&mut self) -> Result<EngineState> {
            Ok(EngineState {
                running: false,
                uptime_secs: 0,
                warnings: vec![],
            })
        }
        fn cleanup(&mut self) -> Result<()> {
            Ok(())
        }
    }

    fn daemon(dir: &Path) -> Arc<Daemon<Idle>> {
        let root = dir.join("bundle");
        std::fs::create_dir_all(&root).unwrap();
        let strategy = Strategy {
            id: "general".into(),
            name: "general".into(),
            description: String::new(),
            supported: true,
            arguments: vec!["--test".into()],
        };
        std::fs::write(
            root.join("strategies.json"),
            serde_json::to_vec(&vec![strategy]).unwrap(),
        )
        .unwrap();
        let data = dir.join("data");
        let controller = crate::service::Controller::new(root, data.clone(), Idle).unwrap();
        Arc::new(Daemon {
            controller: Arc::new(Mutex::new(controller)),
            operations: Arc::new(OperationManager::new(data.clone())),
            telegram: Arc::new(crate::telegram::Manager::new(data)),
        })
    }

    /// Sends `request`, closes the sending side and returns the reply.
    async fn exchange(daemon: &Arc<Daemon<Idle>>, request: Vec<u8>) -> String {
        let (mut ours, theirs) = tokio::io::duplex(64 * 1024);
        let server = tokio::spawn(client(daemon.clone(), theirs));
        let writer = async {
            // A client that stops reading must not block this test.
            let _ = ours.write_all(&request).await;
            let _ = ours.shutdown().await;
            let mut reply = Vec::new();
            let _ = ours.read_to_end(&mut reply).await;
            reply
        };
        let reply = tokio::time::timeout(Duration::from_secs(25), writer)
            .await
            .expect("the server neither answered nor closed");
        server.await.unwrap();
        String::from_utf8_lossy(&reply).into_owned()
    }

    async fn served(daemon: &Arc<Daemon<Idle>>) -> bool {
        exchange(daemon, b"{\"cmd\":\"snapshot\"}\n".to_vec())
            .await
            .contains("\"ok\":true")
    }

    #[tokio::test]
    async fn garbage_gets_an_error_and_the_next_client_is_served() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = daemon(dir.path());
        for request in [
            &b"not json\n"[..],
            b"{\"cmd\":\"no-such-command\"}\n",
            b"{\"cmd\":\"set_strategy\",\"strategy_id\":17}\n",
            b"\xff\xfe\xfd\n",
            b"{\"cmd\":\"snapshot\"",
            b"",
            b"\n",
            b"null\n",
        ] {
            let reply = exchange(&daemon, request.to_vec()).await;
            assert!(
                reply.is_empty() || reply.contains("\"ok\":false"),
                "{request:?} -> {reply}"
            );
        }
        assert!(served(&daemon).await);
    }

    #[tokio::test]
    async fn an_oversized_request_is_cut_off() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = daemon(dir.path());
        let mut huge = b"{\"cmd\":\"add_domain\",\"domain\":\"".to_vec();
        huge.resize(zapret_core::ipc::MAX_MESSAGE + 4096, b'a');
        huge.extend_from_slice(b"\"}\n");
        let reply = exchange(&daemon, huge).await;
        assert!(!reply.contains("\"ok\":true"), "{reply}");
        assert!(served(&daemon).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_that_says_nothing_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = daemon(dir.path());
        let (_ours, theirs) = tokio::io::duplex(1024);
        // Paused time: the 20-second limit passes at once.
        tokio::time::timeout(Duration::from_secs(60), client(daemon.clone(), theirs))
            .await
            .expect("a silent client holds the connection forever");
    }
}
