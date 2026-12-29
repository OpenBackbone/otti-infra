//! Local process spawning and timeout-aware pipe I/O.

use crate::constant as keys;
use crate::error::TransportError;
use crate::text::build_templated_text;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};

#[cfg(not(unix))]
use std::process::ChildStdin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(unix)]
use mio::unix::pipe::{Receiver, Sender};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;

/// Raw output of one spawned process, before text decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutput {
    /// Process exit code.
    pub returncode: i32,
    /// Captured standard output bytes.
    pub stdout: Vec<u8>,
    /// Captured standard error bytes.
    pub stderr: Vec<u8>,
}

/// One local process to run, with optional stdin, working directory and timeout.
///
/// Deliberately has no `Debug` implementation: stdin may carry file contents
/// that must not leak into logs through a formatted command.
#[derive(Clone, PartialEq, Eq)]
pub struct ProcessCommand {
    /// Program and arguments to run.
    pub argv: Vec<String>,
    /// Bytes fed to the process standard input, when any.
    pub stdin_bytes: Option<Vec<u8>>,
    /// Working directory for the process, when it needs a specific one.
    pub working_directory: Option<PathBuf>,
    /// Timeout in seconds after which the process is abandoned, when any.
    pub timeout_seconds: Option<u64>,
}

/// Runs one local process (the `ssh` invocation, or a git revision lookup).
pub trait ProcessRunner {
    /// Runs one command and captures its output.
    fn run_command(&self, command: &ProcessCommand) -> Result<ProcessOutput, TransportError>;
}

/// Process runner spawning real local processes.
pub struct SystemProcessRunner;

impl ProcessRunner for SystemProcessRunner {
    fn run_command(&self, command: &ProcessCommand) -> Result<ProcessOutput, TransportError> {
        run_system_command(command)
    }
}

/// Runs one system process, capturing stdin, stdout, stderr and timeout.
fn run_system_command(command: &ProcessCommand) -> Result<ProcessOutput, TransportError> {
    let program_text = command
        .argv
        .first()
        .map(String::as_str)
        .unwrap_or_default()
        .to_string();
    let mut child = spawn_system_process(command, &program_text)?;
    let mut threads = start_process_io_threads(command, &mut child);
    let deadline = command
        .timeout_seconds
        .map(|seconds| Instant::now() + Duration::from_secs(seconds));
    let status =
        match wait_for_process_status(&mut child, deadline, &program_text, command.timeout_seconds)
        {
            Ok(status) => status,
            Err(error) => {
                threads.cancel_io.store(true, Ordering::Relaxed);
                return Err(error);
            }
        };
    collect_process_output(
        status,
        &mut threads,
        deadline,
        &program_text,
        command.timeout_seconds,
    )
}

/// Spawns the child process for one runner command.
fn spawn_system_process(
    command: &ProcessCommand,
    program_text: &str,
) -> Result<std::process::Child, TransportError> {
    let Some((program, arguments)) = command.argv.split_first() else {
        return Err(build_spawn_error(program_text, "empty argv"));
    };
    let mut process = Command::new(program);
    process.args(arguments);
    match command.stdin_bytes {
        Some(_) => {
            process.stdin(Stdio::piped());
        }
        None => {
            process.stdin(Stdio::null());
        }
    }
    process.stdout(Stdio::piped());
    process.stderr(Stdio::piped());
    if let Some(working_directory) = &command.working_directory {
        process.current_dir(working_directory);
    }
    match process.spawn() {
        Ok(child) => Ok(child),
        Err(error) => Err(build_spawn_error(program_text, &error.to_string())),
    }
}

/// Handle set for the three IO threads of one running child.
struct ProcessIoThreads {
    /// Thread writing the child stdin.
    stdin_handle: Option<std::thread::JoinHandle<()>>,
    /// Thread reading the child stdout.
    stdout_handle: Option<std::thread::JoinHandle<Vec<u8>>>,
    /// Thread reading the child stderr.
    stderr_handle: Option<std::thread::JoinHandle<Vec<u8>>>,
    /// Set on timeout so IO threads stop between chunks and release pipes.
    cancel_io: Arc<AtomicBool>,
}

/// Token registered for the single pipe of each IO poller.
#[cfg(unix)]
const PROCESS_IO_TOKEN: mio::Token = mio::Token(0);

#[cfg(unix)]
fn spawn_pipe_reader<P>(pipe: P, cancel_io: &Arc<AtomicBool>) -> std::thread::JoinHandle<Vec<u8>>
where
    P: Into<Receiver>,
{
    let cancelled = Arc::clone(cancel_io);
    let receiver = pipe.into();
    let polled = receiver.set_nonblocking(true).is_ok();
    std::thread::spawn(move || {
        if polled {
            read_pipe_polled(receiver, &cancelled)
        } else {
            read_pipe_blocking(receiver, &cancelled)
        }
    })
}

/// Starts the stdin writer and stdout/stderr reader threads for one child.
///
/// On unix the parent pipe ends are converted to mio ends and set
/// non-blocking after spawn: only the parent descriptions change flags, so
/// the child's pipe ends keep blocking semantics.
#[cfg(unix)]
fn start_process_io_threads(
    command: &ProcessCommand,
    child: &mut std::process::Child,
) -> ProcessIoThreads {
    let cancel_io = Arc::new(AtomicBool::new(false));
    let stdin_handle = match (&command.stdin_bytes, child.stdin.take()) {
        (Some(bytes), Some(stdin)) => {
            let owned = bytes.clone();
            let cancelled = Arc::clone(&cancel_io);
            let sender = Sender::from(stdin);
            let polled = sender.set_nonblocking(true).is_ok();
            Some(std::thread::spawn(move || {
                if polled {
                    write_process_input_polled(sender, &owned, &cancelled);
                } else {
                    write_process_input_blocking(sender, &owned, &cancelled);
                }
            }))
        }
        _ => None,
    };
    let stdout_handle = child
        .stdout
        .take()
        .map(|stdout| spawn_pipe_reader(stdout, &cancel_io));
    let stderr_handle = child
        .stderr
        .take()
        .map(|stderr| spawn_pipe_reader(stderr, &cancel_io));
    ProcessIoThreads {
        stdin_handle,
        stdout_handle,
        stderr_handle,
        cancel_io,
    }
}

/// Starts the stdin writer and stdout/stderr reader threads for one child.
#[cfg(not(unix))]
fn start_process_io_threads(
    command: &ProcessCommand,
    child: &mut std::process::Child,
) -> ProcessIoThreads {
    let cancel_io = Arc::new(AtomicBool::new(false));
    let stdin_handle = match (&command.stdin_bytes, child.stdin.take()) {
        (Some(bytes), Some(stdin)) => {
            let owned = bytes.clone();
            let cancelled = Arc::clone(&cancel_io);
            Some(std::thread::spawn(move || {
                write_process_input(stdin, &owned, &cancelled);
            }))
        }
        _ => None,
    };
    let stdout_cancelled = Arc::clone(&cancel_io);
    let stdout_handle = child
        .stdout
        .take()
        .map(|stdout| std::thread::spawn(move || read_pipe_to_end(stdout, &stdout_cancelled)));
    let stderr_cancelled = Arc::clone(&cancel_io);
    let stderr_handle = child
        .stderr
        .take()
        .map(|stderr| std::thread::spawn(move || read_pipe_to_end(stderr, &stderr_cancelled)));
    ProcessIoThreads {
        stdin_handle,
        stdout_handle,
        stderr_handle,
        cancel_io,
    }
}

/// Registers one pipe file descriptor with a fresh mio poller.
#[cfg(unix)]
fn register_pipe_poll(fd: std::os::unix::io::RawFd, interest: mio::Interest) -> Option<mio::Poll> {
    let poll = mio::Poll::new().ok()?;
    poll.registry()
        .register(&mut mio::unix::SourceFd(&fd), PROCESS_IO_TOKEN, interest)
        .ok()?;
    Some(poll)
}

/// Outcome of waiting for one mio pipe readiness event.
#[cfg(unix)]
enum PipePollState {
    Ready,
    Retry,
    Stop,
}

/// Waits up to one poll interval for readiness on `PROCESS_IO_TOKEN`.
#[cfg(unix)]
fn poll_pipe_ready(
    poll: &mut mio::Poll,
    events: &mut mio::Events,
    cancelled: &AtomicBool,
) -> PipePollState {
    if cancelled.load(Ordering::Relaxed) {
        return PipePollState::Stop;
    }
    match poll.poll(
        events,
        Some(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS)),
    ) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            return PipePollState::Retry;
        }
        Err(_) => return PipePollState::Stop,
    }
    if cancelled.load(Ordering::Relaxed) {
        return PipePollState::Stop;
    }
    if !events.iter().any(|event| event.token() == PROCESS_IO_TOKEN) {
        return PipePollState::Retry;
    }
    PipePollState::Ready
}

/// Outcome of one non-blocking or blocking chunk transfer step.
enum PipeStep {
    Continue,
    WouldBlock,
    Done,
}

/// Writes up to one chunk from `bytes[*offset..]` and reports whether to retry, wait, or stop.
fn write_one_chunk<W: Write>(input: &mut W, bytes: &[u8], offset: &mut usize) -> PipeStep {
    let end = (*offset + keys::PROCESS_IO_CHUNK_BYTES).min(bytes.len());
    match input.write(&bytes[*offset..end]) {
        Ok(0) => PipeStep::Done,
        Ok(count) => {
            *offset += count;
            if *offset >= bytes.len() {
                PipeStep::Done
            } else {
                PipeStep::Continue
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => PipeStep::WouldBlock,
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => PipeStep::Continue,
        Err(_) => PipeStep::Done,
    }
}

/// Reads up to one chunk into `chunk`, appending to `buffer`, and reports the next step.
fn read_one_chunk<R: Read>(pipe: &mut R, chunk: &mut [u8], buffer: &mut Vec<u8>) -> PipeStep {
    match pipe.read(chunk) {
        Ok(0) => PipeStep::Done,
        Ok(count) => {
            buffer.extend_from_slice(&chunk[..count]);
            PipeStep::Continue
        }
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => PipeStep::WouldBlock,
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => PipeStep::Continue,
        Err(_) => PipeStep::Done,
    }
}

/// Writes process input through a polled non-blocking pipe until done.
///
/// mio readiness is edge-triggered, so each writable event drains writes
/// until `WouldBlock`; cancellation is checked between polls (10 ms) and
/// between writes, releasing the input and pipe promptly on timeout.
#[cfg(unix)]
fn write_process_input_polled(mut input: Sender, bytes: &[u8], cancelled: &AtomicBool) {
    let Some(mut poll) = register_pipe_poll(input.as_raw_fd(), mio::Interest::WRITABLE) else {
        write_process_input_blocking(input, bytes, cancelled);
        return;
    };
    let mut events = mio::Events::with_capacity(1);
    let mut offset = 0;
    while offset < bytes.len() {
        match poll_pipe_ready(&mut poll, &mut events, cancelled) {
            PipePollState::Ready => {}
            PipePollState::Retry => continue,
            PipePollState::Stop => return,
        }
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            match write_one_chunk(&mut input, bytes, &mut offset) {
                PipeStep::Continue => continue,
                PipeStep::WouldBlock => break,
                PipeStep::Done => return,
            }
        }
    }
}

/// Writes process input in chunks, stopping when IO is cancelled.
fn write_process_input_blocking<W: Write>(mut input: W, bytes: &[u8], cancelled: &AtomicBool) {
    let mut offset = 0;
    while offset < bytes.len() {
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        match write_one_chunk(&mut input, bytes, &mut offset) {
            PipeStep::Continue => continue,
            PipeStep::WouldBlock => {
                std::thread::sleep(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS));
            }
            PipeStep::Done => return,
        }
    }
}

/// Writes process input on non-unix platforms.
#[cfg(not(unix))]
fn write_process_input(stdin: ChildStdin, bytes: &[u8], cancelled: &AtomicBool) {
    write_process_input_blocking(stdin, bytes, cancelled);
}

/// Reads one pipe to its end through a polled non-blocking pipe.
///
/// mio readiness is edge-triggered, so each readable event drains reads
/// until `WouldBlock`; cancellation is checked between polls (10 ms) and
/// between reads, dropping the accumulated buffer on timeout.
#[cfg(unix)]
fn read_pipe_polled(mut pipe: Receiver, cancelled: &AtomicBool) -> Vec<u8> {
    let Some(mut poll) = register_pipe_poll(pipe.as_raw_fd(), mio::Interest::READABLE) else {
        return read_pipe_blocking(pipe, cancelled);
    };
    let mut events = mio::Events::with_capacity(1);
    let mut buffer = Vec::new();
    let mut chunk = [0u8; keys::PROCESS_IO_CHUNK_BYTES];
    loop {
        match poll_pipe_ready(&mut poll, &mut events, cancelled) {
            PipePollState::Ready => {}
            PipePollState::Retry => continue,
            PipePollState::Stop if cancelled.load(Ordering::Relaxed) => return Vec::new(),
            PipePollState::Stop => return buffer,
        }
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Vec::new();
            }
            match read_one_chunk(&mut pipe, &mut chunk, &mut buffer) {
                PipeStep::Continue => continue,
                PipeStep::WouldBlock => break,
                PipeStep::Done => return buffer,
            }
        }
    }
}

/// Reads one pipe to its end with blocking reads, stopping between chunks.
fn read_pipe_blocking<R: Read>(mut pipe: R, cancelled: &AtomicBool) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; keys::PROCESS_IO_CHUNK_BYTES];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Vec::new();
        }
        match read_one_chunk(&mut pipe, &mut chunk, &mut buffer) {
            PipeStep::Continue => continue,
            PipeStep::WouldBlock => {
                std::thread::sleep(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS));
            }
            PipeStep::Done => return buffer,
        }
    }
}

/// Reads one pipe to its end on non-unix platforms.
#[cfg(not(unix))]
fn read_pipe_to_end<R: Read>(pipe: R, cancelled: &AtomicBool) -> Vec<u8> {
    read_pipe_blocking(pipe, cancelled)
}

/// Builds the timeout failure for one process.
fn build_timeout_error(program_text: &str, timeout_seconds: Option<u64>) -> TransportError {
    TransportError::new(build_templated_text(
        keys::PROCESS_TIMEOUT_MESSAGE,
        &[
            (keys::PROGRAM_PLACEHOLDER, program_text),
            (
                keys::SECONDS_PLACEHOLDER,
                &timeout_seconds.unwrap_or_default().to_string(),
            ),
        ],
    ))
}

/// Waits for one child to exit, killing it at the deadline.
fn wait_for_process_status(
    child: &mut std::process::Child,
    deadline: Option<Instant>,
    program_text: &str,
    timeout_seconds: Option<u64>,
) -> Result<ExitStatus, TransportError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if deadline.is_some_and(|limit| Instant::now() >= limit) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(build_timeout_error(program_text, timeout_seconds));
                }
                std::thread::sleep(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS));
            }
            Err(error) => return Err(build_spawn_error(program_text, &error.to_string())),
        }
    }
}

/// Returns whether one thread finished before the deadline.
fn wait_for_thread<T>(handle: &std::thread::JoinHandle<T>, deadline: Option<Instant>) -> bool {
    match deadline {
        None => true,
        Some(limit) => loop {
            if handle.is_finished() {
                return true;
            }
            if Instant::now() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS));
        },
    }
}

/// Fails with the timeout error when one thread outlives the deadline.
///
/// On timeout the shared cancellation flag is set so the remaining IO
/// threads stop between chunks instead of buffering output indefinitely.
fn ensure_thread_finished<T>(
    handle: &Option<std::thread::JoinHandle<T>>,
    cancelled: &AtomicBool,
    deadline: Option<Instant>,
    program_text: &str,
    timeout_seconds: Option<u64>,
) -> Result<(), TransportError> {
    match handle {
        Some(handle) if !wait_for_thread(handle, deadline) => {
            cancelled.store(true, Ordering::Relaxed);
            Err(build_timeout_error(program_text, timeout_seconds))
        }
        _ => Ok(()),
    }
}

/// Collects one finished child's output, honouring the deadline throughout.
///
/// A descendant that inherited an output pipe can outlive the child and
/// keep a reader thread past EOF; the join therefore stops at the deadline
/// and cancels IO so the threaded readers release their pipes instead of
/// waiting forever, matching subprocess timeouts.
fn collect_process_output(
    status: ExitStatus,
    threads: &mut ProcessIoThreads,
    deadline: Option<Instant>,
    program_text: &str,
    timeout_seconds: Option<u64>,
) -> Result<ProcessOutput, TransportError> {
    ensure_thread_finished(
        &threads.stdin_handle,
        &threads.cancel_io,
        deadline,
        program_text,
        timeout_seconds,
    )?;
    if let Some(handle) = threads.stdin_handle.take() {
        let _ = handle.join();
    }
    ensure_thread_finished(
        &threads.stdout_handle,
        &threads.cancel_io,
        deadline,
        program_text,
        timeout_seconds,
    )?;
    ensure_thread_finished(
        &threads.stderr_handle,
        &threads.cancel_io,
        deadline,
        program_text,
        timeout_seconds,
    )?;
    let stdout = threads
        .stdout_handle
        .take()
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stderr = threads
        .stderr_handle
        .take()
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    Ok(ProcessOutput {
        returncode: get_returncode(&status),
        stdout,
        stderr,
    })
}

/// Builds one process spawn failure message.
fn build_spawn_error(program: &str, error: &str) -> TransportError {
    TransportError::new(build_templated_text(
        keys::PROCESS_SPAWN_ERROR_MESSAGE,
        &[
            (keys::PROGRAM_PLACEHOLDER, program),
            (keys::ERROR_PLACEHOLDER, error),
        ],
    ))
}

/// Returns the exit code of one finished process, negative when signalled.
fn get_returncode(status: &ExitStatus) -> i32 {
    match status.code() {
        Some(code) => code,
        None => get_signal_returncode(status),
    }
}

/// Returns the negative signal number of one signal-terminated process.
#[cfg(unix)]
fn get_signal_returncode(status: &ExitStatus) -> i32 {
    match status.signal() {
        Some(signal) => -signal,
        None => -1,
    }
}

/// Returns the negative signal number of one signal-terminated process.
#[cfg(not(unix))]
fn get_signal_returncode(_status: &ExitStatus) -> i32 {
    -1
}
