use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind, PipeReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const NAME: &str = "ardia-content-rules";
const READY: [u8; 2] = [b'R', 1];
const STORED: u8 = 0;
const REFUSED: u8 = 1;
const LONGEST: u64 = 1 << 30;
const LONGEST_PROBLEM: u64 = 1 << 20;
const PIPE_ROOM: usize = 512;
const PATIENCE: Patience = Patience {
    start: Duration::from_secs(60),
    list: Duration::from_secs(300),
};

#[derive(Clone, Copy)]
struct Patience {
    start: Duration,
    list: Duration,
}

type Program = (PathBuf, u64, u64);
static PROGRAM: OnceLock<Program> = OnceLock::new();
static STORED_LISTS: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Stored(String),
    Refused(String),
    Ended,
    Unavailable(String),
}

struct Request {
    name: String,
    json: String,
    answer: Box<dyn FnOnce(Outcome) + Send>,
}

pub(super) fn stored_lists() -> usize {
    STORED_LISTS.load(Ordering::Relaxed)
}

fn identity(path: PathBuf) -> Option<Program> {
    let file = std::fs::metadata(&path).ok()?;
    Some((path, file.dev(), file.ino()))
}

pub fn enter_if_requested(end: fn(i32) -> !) {
    let mut args = std::env::args_os();
    if args.next().as_deref() != Some(OsStr::new(NAME)) {
        if let Some(program) = std::env::current_exe().ok().and_then(identity) {
            let _ = PROGRAM.set(program);
        }
        return;
    }
    let Ok(requests) = until_the_end_of(io::stdin(), move || end(0)) else {
        std::process::exit(126);
    };
    let served = args
        .next()
        .and_then(|folder| super::compiling::compiler_in(Path::new(&folder)))
        .is_some_and(|compile| serve(requests, io::stdout().lock(), compile).is_ok());
    std::process::exit(if served { 0 } else { 126 });
}

fn until_the_end_of(
    mut requests: impl Read + Send + 'static,
    ended: impl FnOnce() + Send + 'static,
) -> io::Result<PipeReader> {
    let (reader, mut writer) = io::pipe()?;
    std::thread::Builder::new().spawn(move || {
        let _ = io::copy(&mut requests, &mut writer);
        ended();
    })?;
    Ok(reader)
}

fn whole_milliseconds(left: Duration) -> i32 {
    i32::try_from(left.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
}

struct Timed<'a, T> {
    pipe: &'a mut T,
    until: Instant,
}

impl<'a, T: AsRawFd> Timed<'a, T> {
    fn new(pipe: &'a mut T, until: Instant) -> Self {
        Self { pipe, until }
    }

    fn over(&self) -> bool {
        Instant::now() >= self.until
    }

    fn wait(&self, events: libc::c_short) -> io::Result<()> {
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            let mut pipe = libc::pollfd {
                fd: self.pipe.as_raw_fd(),
                events,
                revents: 0,
            };
            match unsafe { libc::poll(&raw mut pipe, 1, whole_milliseconds(left)) } {
                -1 => return Err(io::Error::last_os_error()),
                0 if self.over() => return Err(ErrorKind::TimedOut.into()),
                0 => {}
                _ => return Ok(()),
            }
        }
    }
}

impl<T: AsRawFd + Read> Read for Timed<'_, T> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        self.wait(libc::POLLIN)?;
        self.pipe.read(into)
    }
}

impl<T: AsRawFd + Write> Write for Timed<'_, T> {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        self.wait(libc::POLLOUT)?;
        if self.over() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.pipe.write(&from[..from.len().min(PIPE_ROOM)])
    }

    fn flush(&mut self) -> io::Result<()> {
        self.pipe.flush()
    }
}

fn read_text(from: &mut impl Read, longest: u64) -> io::Result<Option<String>> {
    let mut size = [0; 8];
    if from.read(&mut size[..1])? == 0 {
        return Ok(None);
    }
    from.read_exact(&mut size[1..])?;
    let size = u64::from_le_bytes(size);
    if size > longest {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut text = String::new();
    if from.take(size).read_to_string(&mut text)? as u64 != size {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(text))
}

fn write_text(to: &mut impl Write, text: &str) -> io::Result<()> {
    to.write_all(&(text.len() as u64).to_le_bytes())?;
    to.write_all(text.as_bytes())
}

fn serve(
    mut requests: impl Read,
    mut answers: impl Write,
    mut compile: impl FnMut(&str, &str) -> Result<(), String>,
) -> io::Result<()> {
    answers.write_all(&READY)?;
    answers.flush()?;
    while let Some(name) = read_text(&mut requests, LONGEST)? {
        let json = read_text(&mut requests, LONGEST)?.ok_or(ErrorKind::UnexpectedEof)?;
        match compile(&name, &json) {
            Ok(()) => answers.write_all(&[STORED])?,
            Err(problem) => {
                answers.write_all(&[REFUSED])?;
                write_text(&mut answers, &problem)?;
            }
        }
        answers.flush()?;
    }
    Ok(())
}

struct Process {
    child: Child,
    requests: Option<ChildStdin>,
    answers: ChildStdout,
    patience: Patience,
}

impl Process {
    fn start(folder: &Path) -> Option<Self> {
        let known = PROGRAM.get()?;
        if identity(known.0.clone()).as_ref() != Some(known) {
            log::warn!("[blocker] Ardia's program changed, so WebKit rules compile in the app");
            return None;
        }
        Self::run(&known.0, &[folder.into()], PATIENCE)
            .inspect_err(|problem| log::warn!("[blocker] no helper for WebKit rules: {problem}"))
            .ok()
    }

    fn run(program: &Path, args: &[OsString], patience: Patience) -> io::Result<Self> {
        let mut child = Command::new(program)
            .arg0(NAME)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let requests = child.stdin.take();
        let answers = child.stdout.take().ok_or(ErrorKind::BrokenPipe)?;
        let mut process = Self {
            child,
            requests,
            answers,
            patience,
        };
        let mut hello = [0; READY.len()];
        Timed::new(&mut process.answers, Instant::now() + patience.start).read_exact(&mut hello)?;
        if hello == READY {
            Ok(process)
        } else {
            Err(ErrorKind::InvalidData.into())
        }
    }
}

trait Compiles {
    fn compile(&mut self, name: &str, json: &str) -> io::Result<Result<(), String>>;
}

impl Compiles for Process {
    fn compile(&mut self, name: &str, json: &str) -> io::Result<Result<(), String>> {
        let until = Instant::now() + self.patience.list;
        let requests = self.requests.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        let made = exchange(
            Timed::new(requests, until),
            Timed::new(&mut self.answers, until),
            name,
            json,
        )?;
        if made.is_ok() {
            STORED_LISTS.fetch_add(1, Ordering::Relaxed);
        }
        Ok(made)
    }
}

fn exchange(
    mut requests: impl Write,
    mut answers: impl Read,
    name: &str,
    json: &str,
) -> io::Result<Result<(), String>> {
    write_text(&mut requests, name)?;
    write_text(&mut requests, json)?;
    requests.flush()?;
    let mut kind = [0];
    answers.read_exact(&mut kind)?;
    match kind[0] {
        STORED => Ok(Ok(())),
        REFUSED => read_text(&mut answers, LONGEST_PROBLEM)?
            .map(Err)
            .ok_or(ErrorKind::UnexpectedEof.into()),
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.requests = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn relay<P: Compiles>(requests: &Receiver<Request>, start: impl FnOnce() -> Option<P>) {
    let mut process = start();
    let available = process.is_some();
    for Request { name, json, answer } in requests {
        let outcome = match &mut process {
            Some(running) => match running.compile(&name, &json) {
                Ok(Ok(())) => Outcome::Stored(json),
                Ok(Err(problem)) => Outcome::Refused(problem),
                Err(problem) => {
                    log::warn!("[blocker] the helper for WebKit rules ended: {problem}");
                    process = None;
                    Outcome::Ended
                }
            },
            None if available => Outcome::Ended,
            None => Outcome::Unavailable(json),
        };
        answer(outcome);
    }
}

pub(super) struct Helper(Sender<Request>);

impl Helper {
    pub(super) fn start(folder: PathBuf) -> Self {
        let (sender, requests) = channel();
        let thread = std::thread::Builder::new().name(NAME.into());
        if let Err(problem) = thread.spawn(move || relay(&requests, || Process::start(&folder))) {
            log::warn!("[blocker] no thread for WebKit rules: {problem}");
        }
        Self(sender)
    }

    pub(super) fn compile(
        &self,
        name: String,
        json: String,
        answer: impl FnOnce(Outcome) + Send + 'static,
    ) {
        let request = Request {
            name,
            json,
            answer: Box::new(answer),
        };
        if let Err(unsent) = self.0.send(request) {
            let Request { json, answer, .. } = unsent.0;
            answer(Outcome::Unavailable(json));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn shell(script: &str) -> io::Result<Process> {
        shell_within(script, PATIENCE)
    }

    fn shell_within(script: &str, patience: Patience) -> io::Result<Process> {
        Process::run(
            Path::new("/bin/sh"),
            &["-c".into(), script.into()],
            patience,
        )
    }

    fn outcomes<P: Compiles>(start: impl FnOnce() -> Option<P>, lists: &[&str]) -> Vec<Outcome> {
        let (sender, requests) = channel();
        let (seen, answers) = channel();
        for json in lists {
            let seen = seen.clone();
            Helper(sender.clone()).compile("list".into(), (*json).into(), move |outcome| {
                let _ = seen.send(outcome);
            });
        }
        drop((sender, seen));
        relay(&requests, start);
        answers.into_iter().collect()
    }

    #[test]
    fn the_helper_answers_each_list_in_order_and_stops_when_ardia_does() {
        let mut requests = Vec::new();
        for text in ["one", "[1]", "two", "[\u{e9}]", "three", ""] {
            write_text(&mut requests, text).unwrap();
        }
        let mut answers = Vec::new();
        let mut seen = Vec::new();
        serve(&requests[..], &mut answers, |name, json| {
            seen.push((name.to_owned(), json.to_owned()));
            if name == "two" {
                Err("bad rule".to_owned())
            } else {
                Ok(())
            }
        })
        .unwrap();
        let sent = [("one", "[1]"), ("two", "[\u{e9}]"), ("three", "")];
        assert_eq!(seen, sent.map(|(a, b)| (a.to_owned(), b.to_owned())));
        let mut expected = READY.to_vec();
        expected.extend([STORED, REFUSED]);
        write_text(&mut expected, "bad rule").unwrap();
        expected.push(STORED);
        assert_eq!(answers, expected);
    }

    #[test]
    fn a_request_cut_short_at_any_byte_compiles_nothing_half_read() {
        let mut whole = Vec::new();
        write_text(&mut whole, "name").unwrap();
        write_text(&mut whole, "[json]").unwrap();
        for end in 1..whole.len() {
            let ended = serve(&whole[..end], Vec::new(), |_, _| panic!("half a list"));
            assert!(ended.is_err(), "cut after {end} bytes");
        }
        assert!(serve(&whole[..0], Vec::new(), |_, _| panic!("no list")).is_ok());
        let huge = (LONGEST + 1).to_le_bytes();
        assert!(read_text(&mut &huge[..], LONGEST).is_err());
        let long_problem = (LONGEST_PROBLEM + 1).to_le_bytes();
        assert!(read_text(&mut &long_problem[..], LONGEST_PROBLEM).is_err());
    }

    #[test]
    fn without_a_helper_every_list_comes_back_to_compile_in_the_app() {
        assert_eq!(
            outcomes(|| None::<Process>, &["[1]", "[2]"]),
            ["[1]", "[2]"].map(|json| Outcome::Unavailable(json.into()))
        );
        for script in ["exit 0", "printf X1", "printf R"] {
            assert!(shell(script).is_err(), "{script}");
        }
        assert!(Process::run(Path::new("/nonexistent/ardia"), &[], PATIENCE).is_err());
    }

    #[test]
    fn a_helper_that_hangs_is_given_up_and_counts_as_one_that_died() {
        let short = Duration::from_millis(200);
        let never_ready = Patience {
            start: short,
            ..PATIENCE
        };
        let hung = shell_within("exec sleep 600", never_ready).err();
        assert_eq!(hung.map(|error| error.kind()), Some(ErrorKind::TimedOut));
        let never_answers = Patience {
            list: short,
            ..PATIENCE
        };
        let hangs = || shell_within(r"printf 'R\001'; exec sleep 600", never_answers).ok();
        let long = "x".repeat(1 << 20);
        for list in ["[1]", long.as_str()] {
            assert_eq!(
                outcomes(hangs, &[list, "[2]"]),
                [Outcome::Ended, Outcome::Ended]
            );
        }
    }

    #[test]
    fn a_long_list_reaches_the_helper_whole() {
        let long = "x".repeat(1 << 20);
        let whole = 16 + "list".len() + long.len();
        let script =
            format!(r"printf 'R\001'; [ $(head -c {whole} | wc -c) = {whole} ] && printf '\000'");
        assert_eq!(
            outcomes(|| shell(&script).ok(), &[&long]),
            [Outcome::Stored(long.clone())]
        );
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Moment {
        BeforeItServes,
        AfterAnswer(usize),
        WhileItCompiles(usize),
    }

    struct Ardia {
        rest: Option<(Sender<Vec<u8>>, Vec<u8>)>,
        ends: Moment,
        noticed: Receiver<()>,
    }

    impl Ardia {
        fn reach(&mut self, now: Moment) {
            if now != self.ends {
                return;
            }
            let (input, rest) = self.rest.take().expect("ends once");
            input.send(rest).unwrap();
            drop(input);
            self.noticed
                .recv_timeout(Duration::from_secs(20))
                .expect("the helper ends without waiting for its list");
        }
    }

    struct Input(Receiver<Vec<u8>>, Vec<u8>);

    impl Read for Input {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            while self.1.is_empty() {
                let Ok(more) = self.0.recv() else {
                    return Ok(0);
                };
                self.1 = more;
            }
            let size = into.len().min(self.1.len());
            into[..size].copy_from_slice(&self.1[..size]);
            self.1.drain(..size);
            Ok(size)
        }
    }

    struct Answers<'a>(&'a std::cell::RefCell<Ardia>, usize);

    impl Write for Answers<'_> {
        fn write(&mut self, from: &[u8]) -> io::Result<usize> {
            Ok(from.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.borrow_mut().reach(Moment::AfterAnswer(self.1));
            self.1 += 1;
            Ok(())
        }
    }

    #[test]
    fn ardia_may_end_at_any_byte_and_moment_and_the_helper_ends_with_it() {
        let mut whole = Vec::new();
        let mut complete = Vec::new();
        for (name, json) in [("a", "[1]"), ("b", "")] {
            write_text(&mut whole, name).unwrap();
            write_text(&mut whole, json).unwrap();
            complete.push(whole.len());
        }
        let lists_in = |bytes: usize| complete.iter().filter(|end| **end <= bytes).count();
        let mut runs = 0;
        for sent in 0..=whole.len() {
            for early in 0..=sent {
                let ready = lists_in(early);
                let moments = [Moment::BeforeItServes]
                    .into_iter()
                    .chain((0..=ready).map(Moment::AfterAnswer))
                    .chain((0..ready).map(Moment::WhileItCompiles));
                for ends in moments {
                    runs += 1;
                    let (input, fed) = channel();
                    let (told, noticed) = channel();
                    input.send(whole[..early].to_vec()).unwrap();
                    let ardia = std::cell::RefCell::new(Ardia {
                        rest: Some((input, whole[early..sent].to_vec())),
                        ends,
                        noticed,
                    });
                    let requests = until_the_end_of(Input(fed, Vec::new()), move || {
                        told.send(()).unwrap();
                    })
                    .unwrap();
                    ardia.borrow_mut().reach(Moment::BeforeItServes);
                    let mut compiled = Vec::new();
                    let served = serve(requests, Answers(&ardia, 0), |name, json| {
                        ardia
                            .borrow_mut()
                            .reach(Moment::WhileItCompiles(compiled.len()));
                        compiled.push((name.to_owned(), json.to_owned()));
                        Ok(())
                    });
                    let state = format!("{early} of {sent} bytes, ends {ends:?}");
                    assert!(ardia.borrow().rest.is_none(), "{state}");
                    assert_eq!(
                        served.is_ok(),
                        sent == 0 || complete.contains(&sent),
                        "{state}"
                    );
                    let wanted = [("a", "[1]"), ("b", "")].map(|(a, b)| (a.into(), b.into()));
                    assert_eq!(compiled, wanted[..lists_in(sent)], "{state}");
                }
            }
        }
        assert!(runs > 1_000, "{runs}");
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Does {
        Stores,
        Refuses,
        Hangs,
        Dies,
        Babbles,
    }

    const EVERYTHING: [Does; 5] = [
        Does::Stores,
        Does::Refuses,
        Does::Hangs,
        Does::Dies,
        Does::Babbles,
    ];

    struct Scripted<'a> {
        does: std::slice::Iter<'a, Does>,
        alive: Arc<AtomicUsize>,
    }

    impl Compiles for Scripted<'_> {
        fn compile(&mut self, _: &str, _: &str) -> io::Result<Result<(), String>> {
            match self.does.next().expect("never asked again after it failed") {
                Does::Stores => Ok(Ok(())),
                Does::Refuses => Ok(Err("no".into())),
                Does::Hangs => Err(ErrorKind::TimedOut.into()),
                Does::Dies => Err(ErrorKind::UnexpectedEof.into()),
                Does::Babbles => Err(ErrorKind::InvalidData.into()),
            }
        }
    }

    impl Drop for Scripted<'_> {
        fn drop(&mut self) {
            self.alive.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn every_course_of_four_lists_answers_each_once_and_ends_a_failed_helper_first() {
        let lists = 4;
        for course in 0..EVERYTHING.len().pow(lists) {
            let does: Vec<Does> = (0..lists)
                .map(|at| EVERYTHING[course / EVERYTHING.len().pow(at) % EVERYTHING.len()])
                .collect();
            let fails = does
                .iter()
                .position(|one| !matches!(one, Does::Stores | Does::Refuses));
            for starts in [true, false] {
                let alive = Arc::new(AtomicUsize::new(usize::from(starts)));
                let (sender, requests) = channel();
                let (seen, answers) = channel();
                for list in 0..does.len() {
                    let (seen, alive) = (seen.clone(), alive.clone());
                    Helper(sender.clone()).compile("list".into(), list.to_string(), move |made| {
                        seen.send((list, made, alive.load(Ordering::SeqCst)))
                            .unwrap();
                    });
                }
                drop((sender, seen));
                let script = Scripted {
                    does: does[..fails.map_or(does.len(), |at| at + 1)].iter(),
                    alive: alive.clone(),
                };
                if starts {
                    relay(&requests, || Some(script));
                } else {
                    std::mem::forget(script);
                    relay(&requests, || None::<Scripted>);
                }
                let wanted: Vec<_> = (0..does.len())
                    .map(|list| {
                        let failed = fails.is_some_and(|at| list >= at);
                        let made = match does[list] {
                            _ if !starts => Outcome::Unavailable(list.to_string()),
                            _ if failed => Outcome::Ended,
                            Does::Stores => Outcome::Stored(list.to_string()),
                            _ => Outcome::Refused("no".into()),
                        };
                        (list, made, usize::from(starts && !failed))
                    })
                    .collect();
                assert_eq!(answers.into_iter().collect::<Vec<_>>(), wanted, "{does:?}");
                assert_eq!(alive.load(Ordering::SeqCst), 0, "{does:?}");
            }
        }
    }

    struct Cut<'a> {
        bytes: &'a [u8],
        then: Option<ErrorKind>,
    }

    impl Read for Cut<'_> {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            if self.bytes.is_empty() {
                return self.then.map_or(Ok(0), |kind| Err(kind.into()));
            }
            into[0] = self.bytes[0];
            self.bytes = &self.bytes[1..];
            Ok(1)
        }
    }

    impl Write for Cut<'_> {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            if self.bytes.is_empty() {
                return self.then.map_or(Ok(0), |kind| Err(kind.into()));
            }
            self.bytes = &self.bytes[1..];
            Ok(1)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn room(bytes: &[u8], then: Option<ErrorKind>) -> Cut<'_> {
        Cut { bytes, then }
    }

    #[test]
    fn an_exchange_cut_short_at_any_byte_is_never_taken_for_an_answer() {
        let mut refusal = vec![REFUSED];
        write_text(&mut refusal, "no").unwrap();
        let sent = vec![0; 16 + "list".len() + "[1]".len()];
        for then in [None, Some(ErrorKind::TimedOut), Some(ErrorKind::BrokenPipe)] {
            for (answer, wanted) in [(vec![STORED], Ok(())), (refusal.clone(), Err("no".into()))] {
                for end in 0..=answer.len() {
                    let made =
                        exchange(room(&sent, then), room(&answer[..end], then), "list", "[1]");
                    if end == answer.len() {
                        assert_eq!(made.unwrap(), wanted);
                    } else {
                        assert!(made.is_err(), "answer cut after {end}, then {then:?}");
                    }
                }
                for end in 0..sent.len() {
                    let made =
                        exchange(room(&sent[..end], then), room(&answer, then), "list", "[1]");
                    assert!(made.is_err(), "request cut after {end}, then {then:?}");
                }
            }
        }
    }

    #[test]
    fn at_the_limit_a_waiting_answer_still_counts_and_nothing_more_is_sent() {
        let (mut answers, mut requests) = io::pipe().unwrap();
        let past = Instant::now();
        let sent = Timed::new(&mut requests, past).write(b"x");
        assert_eq!(sent.unwrap_err().kind(), ErrorKind::TimedOut);
        requests.write_all(&[STORED]).unwrap();
        let mut answer = [REFUSED];
        Timed::new(&mut answers, past)
            .read_exact(&mut answer)
            .unwrap();
        assert_eq!(answer, [STORED]);
        let empty = Timed::new(&mut answers, past).read(&mut answer);
        assert_eq!(empty.unwrap_err().kind(), ErrorKind::TimedOut);
    }

    #[test]
    fn a_limit_never_ends_early_not_even_by_part_of_a_millisecond() {
        for (left, wanted) in [
            (0, 0),
            (1, 1),
            (900_000, 1),
            (1_000_000, 1),
            (1_000_001, 2),
            (u64::MAX, i32::MAX),
        ] {
            assert_eq!(whole_milliseconds(Duration::from_nanos(left)), wanted);
        }
        let (mut answers, requests) = io::pipe().unwrap();
        for left in (50..2_500).step_by(50) {
            let until = Instant::now() + Duration::from_micros(left);
            let nothing = Timed::new(&mut answers, until).read(&mut [0]);
            assert!(Instant::now() >= until, "ended early with {left} us left");
            assert_eq!(nothing.unwrap_err().kind(), ErrorKind::TimedOut);
        }
        drop(requests);
    }

    #[test]
    fn a_helper_that_dies_on_a_list_ends_that_list_and_the_rest() {
        let dies = || shell(r"printf 'R\001'; head -c 1 >/dev/null; exit 1").ok();
        assert_eq!(
            outcomes(dies, &["[1]", "[2]"]),
            [Outcome::Ended, Outcome::Ended]
        );
        let answers = || {
            shell(r"printf 'R\001\000\001\002\000\000\000\000\000\000\000no'; cat >/dev/null").ok()
        };
        assert_eq!(
            outcomes(answers, &["[1]", "[2]"]),
            [Outcome::Stored("[1]".into()), Outcome::Refused("no".into())]
        );
    }
}
