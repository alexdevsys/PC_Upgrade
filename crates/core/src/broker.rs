//! Elevated broker protocol (ADR-005, ADR-012, ARCHITECTURE §7.4).
//!
//! Transport-independent: the real channel is a named pipe (in `sys-windows`
//! with `apply`), the tests use anonymous pipes. Frames are a little-endian
//! `u32` length followed by that many bytes of JSON. The broker only
//! deserializes the closed [`Request`] enum, validates every action, refuses
//! actions that do not need elevation (they run unelevated in the app) and
//! answers one response per request.

use std::io::{self, Read, Write};
use std::sync::{Mutex, PoisonError};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::SysError;
use crate::action::{Action, State};
use crate::batch::{Applier, StateReader};
use crate::journal::RestorePoint;

/// Largest accepted frame. Requests are a few hundred bytes.
pub const MAX_FRAME: u32 = 64 * 1024;
/// Restore point descriptions are cut to this many characters (`SRSetRestorePointW` limit is 64).
pub const MAX_DESCRIPTION: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// First message; both sides must run the same exe version.
    Hello {
        version: String,
    },
    Read {
        action: Action,
    },
    Write {
        action: Action,
        state: State,
    },
    RestorePoint {
        description: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Response {
    Hello { version: String },
    State { state: State },
    Done,
    RestorePoint { outcome: RestorePoint },
    Error { error: WireError },
}

/// [`SysError`] as it crosses the pipe (contexts become owned strings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireError {
    AccessDenied,
    NotFound,
    Unsupported,
    Cancelled,
    InUse,
    Invalid(String),
    Other { code: i64, context: String },
}

impl From<&SysError> for WireError {
    fn from(e: &SysError) -> Self {
        match e {
            SysError::AccessDenied => Self::AccessDenied,
            SysError::NotFound => Self::NotFound,
            SysError::Unsupported => Self::Unsupported,
            SysError::Cancelled => Self::Cancelled,
            SysError::InUse => Self::InUse,
            SysError::Invalid(why) => Self::Invalid((*why).to_owned()),
            SysError::Other { code, context } => Self::Other { code: *code, context: (*context).to_owned() },
        }
    }
}

impl From<WireError> for SysError {
    fn from(e: WireError) -> Self {
        match e {
            WireError::AccessDenied => Self::AccessDenied,
            WireError::NotFound => Self::NotFound,
            WireError::Unsupported => Self::Unsupported,
            WireError::Cancelled => Self::Cancelled,
            WireError::InUse => Self::InUse,
            WireError::Invalid(_) => Self::Invalid("refused by the elevated helper"),
            WireError::Other { code, .. } => Self::Other { code, context: "elevated helper" },
        }
    }
}

pub fn write_frame(w: &mut impl Write, msg: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(msg).map_err(io::Error::other)?;
    let len = u32::try_from(body.len())
        .ok()
        .filter(|&l| l <= MAX_FRAME)
        .ok_or_else(|| io::Error::other("frame too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(&body)?;
    w.flush()
}

/// Reads one frame. `Ok(None)` on a clean end of stream before a frame starts.
pub fn read_frame<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<Option<T>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len);
    if len == 0 || len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad frame length"));
    }
    let mut body = vec![0u8; len as usize];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body).map(Some).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn check_description(d: &str) -> Result<(), SysError> {
    if d.is_empty() || d.chars().count() > MAX_DESCRIPTION || d.chars().any(char::is_control) {
        Err(SysError::Invalid("restore point description"))
    } else {
        Ok(())
    }
}

fn check_elevated_action(action: &Action) -> Result<(), SysError> {
    action.validate()?;
    if action.needs_elevation() { Ok(()) } else { Err(SysError::Invalid("action does not need elevation")) }
}

fn handle(applier: &dyn Applier, req: Request) -> Response {
    let result = match req {
        Request::Hello { .. } => Err(SysError::Invalid("unexpected hello")),
        Request::Read { action } => check_elevated_action(&action)
            .and_then(|()| applier.read_state(&action))
            .map(|state| Response::State { state }),
        Request::Write { action, state } => check_elevated_action(&action)
            .and_then(|()| if action.accepts(&state) { Ok(()) } else { Err(SysError::Invalid("state")) })
            .and_then(|()| applier.write_state(&action, &state))
            .map(|()| Response::Done),
        Request::RestorePoint { description } => check_description(&description)
            .and_then(|()| applier.create_restore_point(&description))
            .map(|outcome| Response::RestorePoint { outcome }),
    };
    result.unwrap_or_else(|e| Response::Error { error: WireError::from(&e) })
}

/// Broker side: answers requests until the app closes the stream. The first
/// frame must be a `Hello` with exactly `version`; anything else ends the
/// session. A malformed frame also ends it (the peer is not our app).
pub fn serve(stream: &mut (impl Read + Write), applier: &dyn Applier, version: &str) -> io::Result<()> {
    match read_frame::<Request>(stream)? {
        Some(Request::Hello { version: v }) if v == version => {
            write_frame(stream, &Response::Hello { version: version.to_owned() })?;
        }
        Some(_) => {
            let error = WireError::Invalid("version mismatch or missing hello".into());
            write_frame(stream, &Response::Error { error })?;
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad hello"));
        }
        None => return Ok(()),
    }
    while let Some(req) = read_frame::<Request>(stream)? {
        write_frame(stream, &handle(applier, req))?;
    }
    Ok(())
}

/// App side: an [`Applier`] that forwards every call to the broker.
#[derive(Debug)]
pub struct BrokerClient<S> {
    stream: Mutex<S>,
}

fn pipe_error(e: &io::Error) -> SysError {
    SysError::Other { code: e.raw_os_error().map_or(-1, i64::from), context: "elevated helper connection" }
}

impl<S: Read + Write + Send> BrokerClient<S> {
    /// Sends `Hello` and checks the broker answers with the same version.
    pub fn connect(mut stream: S, version: &str) -> Result<Self, SysError> {
        write_frame(&mut stream, &Request::Hello { version: version.to_owned() }).map_err(|e| pipe_error(&e))?;
        match read_frame::<Response>(&mut stream).map_err(|e| pipe_error(&e))? {
            Some(Response::Hello { version: v }) if v == version => Ok(Self { stream: Mutex::new(stream) }),
            _ => Err(SysError::Invalid("elevated helper version mismatch")),
        }
    }

    fn call(&self, req: &Request) -> Result<Response, SysError> {
        let mut s = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        write_frame(&mut *s, req).map_err(|e| pipe_error(&e))?;
        match read_frame::<Response>(&mut *s).map_err(|e| pipe_error(&e))? {
            Some(Response::Error { error }) => Err(error.into()),
            Some(r) => Ok(r),
            None => Err(SysError::Other { code: -1, context: "elevated helper closed" }),
        }
    }
}

fn unexpected() -> SysError {
    SysError::Invalid("unexpected answer from the elevated helper")
}

impl<S: Read + Write + Send> StateReader for BrokerClient<S> {
    fn read_state(&self, action: &Action) -> Result<State, SysError> {
        match self.call(&Request::Read { action: action.clone() })? {
            Response::State { state } if action.accepts(&state) => Ok(state),
            _ => Err(unexpected()),
        }
    }
}

impl<S: Read + Write + Send> Applier for BrokerClient<S> {
    fn write_state(&self, action: &Action, state: &State) -> Result<(), SysError> {
        match self.call(&Request::Write { action: action.clone(), state: state.clone() })? {
            Response::Done => Ok(()),
            _ => Err(unexpected()),
        }
    }

    fn create_restore_point(&self, description: &str) -> Result<RestorePoint, SysError> {
        let description: String = description.chars().filter(|c| !c.is_control()).take(MAX_DESCRIPTION).collect();
        match self.call(&Request::RestorePoint { description })? {
            Response::RestorePoint { outcome } => Ok(outcome),
            _ => Err(unexpected()),
        }
    }

    fn elevated(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::io::{PipeReader, PipeWriter};

    use super::*;
    use crate::action::ServiceStart;
    use crate::batch::tests::{MemApplier, svc};
    use crate::inventory::StartupLocation;

    /// One end of a duplex channel made of two anonymous pipes.
    #[derive(Debug)]
    struct Duplex {
        r: PipeReader,
        w: PipeWriter,
    }
    impl Read for Duplex {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.r.read(buf)
        }
    }
    impl Write for Duplex {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.w.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.w.flush()
        }
    }

    fn pair() -> (Duplex, Duplex) {
        let (r1, w1) = io::pipe().unwrap();
        let (r2, w2) = io::pipe().unwrap();
        (Duplex { r: r1, w: w2 }, Duplex { r: r2, w: w1 })
    }

    fn spawn_broker(applier: MemApplier) -> (Duplex, std::thread::JoinHandle<(io::Result<()>, MemApplier)>) {
        let (app, mut broker) = pair();
        let h = std::thread::spawn(move || {
            let r = serve(&mut broker, &applier, "1.0");
            (r, applier)
        });
        (app, h)
    }

    #[test]
    fn round_trip_through_the_broker() {
        let a = svc("SysMain", ServiceStart::Disabled);
        let (app, h) = spawn_broker(MemApplier::with(&[(&a, State::ServiceStart(ServiceStart::Auto))]));
        let client = BrokerClient::connect(app, "1.0").unwrap();
        assert_eq!(client.read_state(&a).unwrap(), State::ServiceStart(ServiceStart::Auto));
        client.write_state(&a, &a.target()).unwrap();
        assert_eq!(client.create_restore_point("PC_Upgrade\n batch").unwrap(), RestorePoint::Created);
        // Errors cross the pipe.
        let missing = svc("Nope", ServiceStart::Manual);
        assert_eq!(client.read_state(&missing), Err(SysError::NotFound));
        drop(client);
        let (result, applier) = h.join().unwrap();
        result.unwrap();
        assert_eq!(applier.get(&a), Some(State::ServiceStart(ServiceStart::Disabled)));
    }

    #[test]
    fn broker_refuses_invalid_and_unelevated_requests() {
        let user_run = Action::SetStartupEnabled {
            location: StartupLocation::UserRun { once: false },
            name: "x".into(),
            enabled: false,
        };
        let (app, h) = spawn_broker(MemApplier::with(&[(&user_run, State::Enabled(true))]));
        let client = BrokerClient::connect(app, "1.0").unwrap();
        assert!(matches!(client.write_state(&user_run, &State::Enabled(false)), Err(SysError::Invalid(_))));
        let bad = svc("..\\x", ServiceStart::Manual);
        assert!(matches!(client.read_state(&bad), Err(SysError::Invalid(_))));
        let wrong_state = svc("x", ServiceStart::Manual);
        assert!(matches!(client.write_state(&wrong_state, &State::Enabled(true)), Err(SysError::Invalid(_))));
        drop(client);
        let (result, applier) = h.join().unwrap();
        result.unwrap();
        assert_eq!(*applier.writes.lock().unwrap(), 0);
    }

    #[test]
    fn version_mismatch_ends_the_session() {
        let (app, h) = spawn_broker(MemApplier::default());
        assert!(BrokerClient::connect(app, "2.0").is_err());
        assert!(h.join().unwrap().0.is_err());
    }

    #[test]
    fn oversized_or_garbage_frames_are_rejected() {
        let mut big = Vec::new();
        big.extend_from_slice(&(MAX_FRAME + 1).to_le_bytes());
        assert!(read_frame::<Request>(&mut big.as_slice()).is_err());
        let mut garbage = Vec::new();
        garbage.extend_from_slice(&3u32.to_le_bytes());
        garbage.extend_from_slice(b"rm ");
        assert!(read_frame::<Request>(&mut garbage.as_slice()).is_err());
        let unknown = br#"{"op":"run","cmd":"calc"}"#;
        let mut frame = (unknown.len() as u32).to_le_bytes().to_vec();
        frame.extend_from_slice(unknown);
        assert!(read_frame::<Request>(&mut frame.as_slice()).is_err());
        assert!(read_frame::<Request>(&mut [].as_slice()).unwrap().is_none());
    }
}
