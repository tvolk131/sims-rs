//! The co-op transports: the iroh bridge and the in-memory transport.

use super::*;

/// Owns a bound [`IrohTransport`] alongside its dedicated background Tokio
/// runtime so the synchronous `winit` loop never blocks on async I/O and
/// teardown closes the `iroh::Endpoint` cleanly with zero leaked threads.
pub struct IrohBridge {
    transport: Option<IrohTransport>,
    runtime: Option<tokio::runtime::Runtime>,
    local_addr: PeerAddress,
    invite_ticket: String,
}

impl IrohBridge {
    /// Wraps an already-bound [`IrohTransport`] and its dedicated Tokio runtime.
    pub fn from_parts(
        transport: IrohTransport,
        runtime: tokio::runtime::Runtime,
    ) -> Result<Self, String> {
        let local_addr = transport.local_address().clone();
        let invite_ticket = transport
            .invite_ticket()
            .encode_string()
            .map_err(|e| format!("could not encode invite ticket: {e}"))?;
        Ok(Self {
            transport: Some(transport),
            runtime: Some(runtime),
            local_addr,
            invite_ticket,
        })
    }

    /// Synchronously binds a new [`IrohBridge`] on its own dedicated Tokio
    /// runtime (intended for loopback tests and CLI bootstrapping).
    pub fn bind_blocking(config: IrohConfig) -> Result<Self, String> {
        let runtime = build_iroh_runtime()?;
        let transport = runtime
            .block_on(IrohTransport::bind(config))
            .map_err(|e| format!("could not bind iroh endpoint: {e}"))?;
        Self::from_parts(transport, runtime)
    }

    /// Returns this endpoint's shareable `simscoop1...` invite ticket string.
    pub fn invite_ticket_string(&self) -> &str {
        &self.invite_ticket
    }

    /// Gracefully closes all peer connections, closes the `iroh::Endpoint`,
    /// and shuts down the background Tokio runtime cleanly.
    pub fn shutdown(&mut self) {
        if let (Some(transport), Some(runtime)) = (self.transport.take(), self.runtime.take()) {
            runtime.block_on(async {
                tokio::time::sleep(GOODBYE_DRAIN_WINDOW).await;
                let _ = tokio::time::timeout(IROH_CLOSE_TIMEOUT, transport.close()).await;
            });
            runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
        } else if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
        }
    }

    /// Moves endpoint drain + close and runtime shutdown onto a short-lived
    /// background thread so interactive UI Cancel/Leave never blocks the
    /// `winit` event loop while still letting `Goodbye` frames drain cleanly.
    pub fn shutdown_background(&mut self) {
        let transport = self.transport.take();
        let runtime = self.runtime.take();
        if transport.is_none() && runtime.is_none() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("sims-coop-close".into())
            .spawn(move || match (transport, runtime) {
                (Some(transport), Some(runtime)) => {
                    runtime.block_on(async {
                        tokio::time::sleep(GOODBYE_DRAIN_WINDOW).await;
                        let _ = tokio::time::timeout(IROH_CLOSE_TIMEOUT, transport.close()).await;
                    });
                    runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
                }
                (None, Some(runtime)) => {
                    runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
                }
                _ => {}
            });
        if spawned.is_err() {
            // Fall back cleanly if OS thread spawn fails.
        }
    }
}

impl Drop for IrohBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Transport for IrohBridge {
    fn local_address(&self) -> &PeerAddress {
        &self.local_addr
    }

    fn connect(&mut self, addr: &PeerAddress) -> Result<(), TransportError> {
        self.transport
            .as_mut()
            .ok_or(TransportError::Closed)?
            .connect(addr)
    }

    fn disconnect(&mut self, peer: &PeerAddress) -> Result<(), TransportError> {
        self.transport
            .as_mut()
            .ok_or(TransportError::Closed)?
            .disconnect(peer)
    }

    fn send(&mut self, to: &PeerAddress, message: WireMessage) -> Result<(), TransportError> {
        self.transport
            .as_mut()
            .ok_or(TransportError::Closed)?
            .send(to, message)
    }

    fn drain_events(&mut self) -> Vec<TransportEvent> {
        self.transport
            .as_mut()
            .map_or_else(Vec::new, Transport::drain_events)
    }

    fn connected_peers(&self) -> Vec<PeerAddress> {
        self.transport
            .as_ref()
            .map_or_else(Vec::new, Transport::connected_peers)
    }
}

/// Thread-local handle wrapping a deterministic [`MemoryNodeTransport`] so
/// [`CoopTransport`], [`CoopController`], [`crate::Game`], and
/// [`crate::neighborhood::NeighborhoodShell`] remain `Send` (required by the
/// background startup loader in `main.rs`) with zero `unsafe` code.
pub struct MemoryTransportHandle {
    id: u64,
    local_addr: PeerAddress,
}

static NEXT_MEMORY_TRANSPORT_ID: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

thread_local! {
    static MEMORY_TRANSPORTS: std::cell::RefCell<BTreeMap<u64, MemoryNodeTransport>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

impl MemoryTransportHandle {
    /// Registers `transport` on the current thread and returns a `Send` handle.
    pub fn new(transport: MemoryNodeTransport) -> Self {
        let local_addr = transport.local_address().clone();
        let id = NEXT_MEMORY_TRANSPORT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        MEMORY_TRANSPORTS.with(|slot| {
            slot.borrow_mut().insert(id, transport);
        });
        Self { id, local_addr }
    }

    fn with_mut<T>(
        &self,
        f: impl FnOnce(&mut MemoryNodeTransport) -> T,
    ) -> Result<T, TransportError> {
        MEMORY_TRANSPORTS.with(|slot| {
            let mut map = slot.borrow_mut();
            let transport = map.get_mut(&self.id).ok_or(TransportError::Closed)?;
            Ok(f(transport))
        })
    }

    fn with_ref<T>(&self, f: impl FnOnce(&MemoryNodeTransport) -> T) -> Option<T> {
        MEMORY_TRANSPORTS.with(|slot| {
            let map = slot.borrow();
            map.get(&self.id).map(f)
        })
    }
}

impl Drop for MemoryTransportHandle {
    fn drop(&mut self) {
        let _ = MEMORY_TRANSPORTS.try_with(|slot| {
            slot.borrow_mut().remove(&self.id);
        });
    }
}

impl Transport for MemoryTransportHandle {
    fn local_address(&self) -> &PeerAddress {
        &self.local_addr
    }

    fn connect(&mut self, addr: &PeerAddress) -> Result<(), TransportError> {
        self.with_mut(|t| t.connect(addr))?
    }

    fn disconnect(&mut self, peer: &PeerAddress) -> Result<(), TransportError> {
        self.with_mut(|t| t.disconnect(peer))?
    }

    fn send(&mut self, to: &PeerAddress, message: WireMessage) -> Result<(), TransportError> {
        self.with_mut(|t| t.send(to, message))?
    }

    fn drain_events(&mut self) -> Vec<TransportEvent> {
        self.with_mut(Transport::drain_events).unwrap_or_default()
    }

    fn connected_peers(&self) -> Vec<PeerAddress> {
        self.with_ref(Transport::connected_peers)
            .unwrap_or_default()
    }
}

/// Unified non-blocking transport enum driven identically by [`CoopController`]
/// for both deterministic [`MemoryMesh`](sims_net::MemoryMesh) tests and live
/// [`IrohTransport`] P2P / loopback sessions.
pub enum CoopTransport {
    Memory(MemoryTransportHandle),
    Iroh(IrohBridge),
}

impl CoopTransport {
    /// Wraps a deterministic [`MemoryNodeTransport`] for headless tests.
    pub fn memory(transport: MemoryNodeTransport) -> Self {
        Self::Memory(MemoryTransportHandle::new(transport))
    }

    /// Returns the shareable `simscoop1...` invite ticket if backed by `iroh`.
    pub fn invite_ticket_string(&self) -> Option<String> {
        match self {
            Self::Memory(_) => None,
            Self::Iroh(bridge) => Some(bridge.invite_ticket_string().to_owned()),
        }
    }

    /// Cleanly shuts down the underlying transport (closing `iroh` endpoint and
    /// joining/stopping its worker runtime if present).
    pub fn shutdown(&mut self) {
        if let Self::Iroh(bridge) = self {
            bridge.shutdown();
        }
    }

    /// Non-blocking interactive teardown of the underlying transport so the UI
    /// thread never stalls on `Goodbye` drain or Tokio worker shutdown.
    pub fn shutdown_background(&mut self) {
        if let Self::Iroh(bridge) = self {
            bridge.shutdown_background();
        }
    }
}

impl From<MemoryNodeTransport> for CoopTransport {
    fn from(transport: MemoryNodeTransport) -> Self {
        Self::memory(transport)
    }
}

impl From<IrohBridge> for CoopTransport {
    fn from(bridge: IrohBridge) -> Self {
        Self::Iroh(bridge)
    }
}

impl Transport for CoopTransport {
    fn local_address(&self) -> &PeerAddress {
        match self {
            Self::Memory(t) => t.local_address(),
            Self::Iroh(t) => t.local_address(),
        }
    }

    fn connect(&mut self, addr: &PeerAddress) -> Result<(), TransportError> {
        match self {
            Self::Memory(t) => t.connect(addr),
            Self::Iroh(t) => t.connect(addr),
        }
    }

    fn disconnect(&mut self, peer: &PeerAddress) -> Result<(), TransportError> {
        match self {
            Self::Memory(t) => t.disconnect(peer),
            Self::Iroh(t) => t.disconnect(peer),
        }
    }

    fn send(&mut self, to: &PeerAddress, message: WireMessage) -> Result<(), TransportError> {
        match self {
            Self::Memory(t) => t.send(to, message),
            Self::Iroh(t) => t.send(to, message),
        }
    }

    fn drain_events(&mut self) -> Vec<TransportEvent> {
        match self {
            Self::Memory(t) => t.drain_events(),
            Self::Iroh(t) => t.drain_events(),
        }
    }

    fn connected_peers(&self) -> Vec<PeerAddress> {
        match self {
            Self::Memory(t) => t.connected_peers(),
            Self::Iroh(t) => t.connected_peers(),
        }
    }
}
