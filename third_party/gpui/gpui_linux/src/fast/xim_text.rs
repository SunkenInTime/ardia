use std::{io::IoSlice, mem, rc::Rc};

use x11rb::{
    connection::{
        BufWithFds, Connection, DiscardMode, RawEventAndSeqNumber, ReplyOrError, RequestConnection,
        RequestKind, SequenceNumber,
    },
    cookie::{Cookie, CookieWithFds, VoidCookie},
    errors::{ConnectionError, ParseError, ReplyOrIdError},
    protocol::{Event, xproto::Setup},
    utils::RawFdContainer,
    x11_utils::{ExtensionInformation, TryParse, TryParseFd, X11Error},
    xcb_ffi::XCBConnection,
};
use xim::{
    CommitData, Request, XimWrite as _,
    x11rb::{HasConnection, X11rbClient},
};

type XcbBuf = <XCBConnection as RequestConnection>::Buf;

pub(crate) type XimClient = X11rbClient<XimConnection>;

pub(crate) struct XimConnection(Rc<XCBConnection>);

impl XimConnection {
    pub(crate) fn new(connection: &Rc<XCBConnection>) -> Self {
        Self(connection.clone())
    }
}

impl HasConnection for XimConnection {
    type Connection = Self;

    fn conn(&self) -> &Self {
        self
    }
}

#[derive(Debug)]
pub(crate) enum XimBuf {
    Received(XcbBuf),
    Rewritten(Vec<u8>),
}

impl AsRef<[u8]> for XimBuf {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Received(bytes) => bytes.as_ref(),
            Self::Rewritten(bytes) => bytes,
        }
    }
}

impl RequestConnection for XimConnection {
    type Buf = XimBuf;

    fn send_request_with_reply<R: TryParse>(
        &self,
        bufs: &[IoSlice<'_>],
        fds: Vec<RawFdContainer>,
    ) -> Result<Cookie<'_, Self, R>, ConnectionError> {
        let cookie = self.0.send_request_with_reply::<R>(bufs, fds)?;
        let sequence = cookie.sequence_number();
        mem::forget(cookie);
        Ok(Cookie::new(self, sequence))
    }

    fn send_request_with_reply_with_fds<R: TryParseFd>(
        &self,
        bufs: &[IoSlice<'_>],
        fds: Vec<RawFdContainer>,
    ) -> Result<CookieWithFds<'_, Self, R>, ConnectionError> {
        let cookie = self.0.send_request_with_reply_with_fds::<R>(bufs, fds)?;
        let sequence = cookie.sequence_number();
        mem::forget(cookie);
        Ok(CookieWithFds::new(self, sequence))
    }

    fn send_request_without_reply(
        &self,
        bufs: &[IoSlice<'_>],
        fds: Vec<RawFdContainer>,
    ) -> Result<VoidCookie<'_, Self>, ConnectionError> {
        let cookie = self.0.send_request_without_reply(bufs, fds)?;
        let sequence = cookie.sequence_number();
        mem::forget(cookie);
        Ok(VoidCookie::new(self, sequence))
    }

    fn discard_reply(&self, sequence: SequenceNumber, kind: RequestKind, mode: DiscardMode) {
        self.0.discard_reply(sequence, kind, mode)
    }

    fn prefetch_extension_information(&self, name: &'static str) -> Result<(), ConnectionError> {
        self.0.prefetch_extension_information(name)
    }

    fn extension_information(
        &self,
        name: &'static str,
    ) -> Result<Option<ExtensionInformation>, ConnectionError> {
        self.0.extension_information(name)
    }

    fn wait_for_reply_or_raw_error(
        &self,
        sequence: SequenceNumber,
    ) -> Result<ReplyOrError<XimBuf>, ConnectionError> {
        Ok(match self.0.wait_for_reply_or_raw_error(sequence)? {
            ReplyOrError::Reply(reply) => ReplyOrError::Reply(match rewrite_reply(&reply) {
                Some(rewritten) => XimBuf::Rewritten(rewritten),
                None => XimBuf::Received(reply),
            }),
            ReplyOrError::Error(error) => ReplyOrError::Error(XimBuf::Received(error)),
        })
    }

    fn wait_for_reply(&self, sequence: SequenceNumber) -> Result<Option<XimBuf>, ConnectionError> {
        Ok(self.0.wait_for_reply(sequence)?.map(XimBuf::Received))
    }

    fn wait_for_reply_with_fds_raw(
        &self,
        sequence: SequenceNumber,
    ) -> Result<ReplyOrError<BufWithFds<XimBuf>, XimBuf>, ConnectionError> {
        Ok(match self.0.wait_for_reply_with_fds_raw(sequence)? {
            ReplyOrError::Reply((reply, fds)) => {
                ReplyOrError::Reply((XimBuf::Received(reply), fds))
            }
            ReplyOrError::Error(error) => ReplyOrError::Error(XimBuf::Received(error)),
        })
    }

    fn check_for_raw_error(
        &self,
        sequence: SequenceNumber,
    ) -> Result<Option<XimBuf>, ConnectionError> {
        Ok(self.0.check_for_raw_error(sequence)?.map(XimBuf::Received))
    }

    fn prefetch_maximum_request_bytes(&self) {
        self.0.prefetch_maximum_request_bytes()
    }

    fn maximum_request_bytes(&self) -> usize {
        self.0.maximum_request_bytes()
    }

    fn parse_error(&self, error: &[u8]) -> Result<X11Error, ParseError> {
        self.0.parse_error(error)
    }

    fn parse_event(&self, event: &[u8]) -> Result<Event, ParseError> {
        self.0.parse_event(event)
    }
}

impl Connection for XimConnection {
    fn wait_for_raw_event_with_sequence(
        &self,
    ) -> Result<RawEventAndSeqNumber<XimBuf>, ConnectionError> {
        let (event, sequence) = self.0.wait_for_raw_event_with_sequence()?;
        Ok((XimBuf::Received(event), sequence))
    }

    fn poll_for_raw_event_with_sequence(
        &self,
    ) -> Result<Option<RawEventAndSeqNumber<XimBuf>>, ConnectionError> {
        let event = self.0.poll_for_raw_event_with_sequence()?;
        Ok(event.map(|(event, sequence)| (XimBuf::Received(event), sequence)))
    }

    fn flush(&self) -> Result<(), ConnectionError> {
        self.0.flush()
    }

    fn setup(&self) -> &Setup {
        self.0.setup()
    }

    fn generate_id(&self) -> Result<u32, ReplyOrIdError> {
        self.0.generate_id()
    }
}

fn rewrite_reply(reply: &[u8]) -> Option<Vec<u8>> {
    const VALUE_LENGTH: std::ops::Range<usize> = 16..20;
    const HEADER: usize = 32;

    let value = reply.get(HEADER..)?;
    if !may_need_rewriting(message_text(value)?) {
        return None;
    }
    let length = u32::from_ne_bytes(reply[VALUE_LENGTH].try_into().ok()?) as usize;
    let message = rewrite_message(value.get(..length)?)?;
    let mut rewritten = reply[..HEADER].to_vec();
    rewritten[4..8].copy_from_slice(&(message.len() as u32 / 4).to_ne_bytes());
    rewritten[VALUE_LENGTH].copy_from_slice(&(message.len() as u32).to_ne_bytes());
    rewritten.extend_from_slice(&message);
    Some(rewritten)
}

fn message_text(message: &[u8]) -> Option<&[u8]> {
    let u16_at = |at: usize| {
        Some(u16::from_ne_bytes(
            message.get(at..at + 2)?.try_into().ok()?,
        ))
    };
    let text = match message.first()? {
        63 if matches!(u16_at(8)?, 2 | 3) => 12,
        75 => 26,
        _ => return None,
    };
    message.get(text..text + u16_at(text - 2)? as usize)
}

fn may_need_rewriting(text: &[u8]) -> bool {
    text.contains(&0x1b)
        && (!text.is_ascii()
            || text.iter().zip(&text[1..]).fold(false, |found, (a, b)| {
                found | ((*a == 0x1b) & ((*b == b'(') | (*b == b'%')))
            }))
}

fn rewrite_message(message: &[u8]) -> Option<Vec<u8>> {
    let mut request: Request = xim::read(message).ok()?;
    let text = match &mut request {
        Request::Commit {
            data: CommitData::Chars { commited, .. },
            ..
        } => commited,
        Request::PreeditDraw { preedit_string, .. } => preedit_string,
        _ => return None,
    };
    *text = rewrite_compound_text(text).filter(|text| text.len() <= u16::MAX as usize)?;
    let mut rewritten = vec![0; request.size()];
    xim::write(&request, &mut rewritten);
    Some(rewritten)
}

fn rewrite_compound_text(text: &[u8]) -> Option<Vec<u8>> {
    let mut low: Option<&[u8]> = None;
    let mut high: &[u8] = b"-A";

    let mut segments = text.split(|byte| *byte == 0x1b);
    let mut rewritten = segments.next()?.to_vec();
    let mut push = |escape: &[u8], run: &[u8]| {
        rewritten.push(0x1b);
        rewritten.extend_from_slice(escape);
        rewritten.extend_from_slice(run);
    };
    for segment in segments {
        let run = match segment {
            [b'(', b'B' | b'J', run @ ..] => {
                low = None;
                run
            }
            [b'$', b'(', _, run @ ..] => {
                low = Some(&segment[..3]);
                run
            }
            [b'-', _, run @ ..] => {
                high = &segment[..2];
                run
            }
            [b'%', b'@', run @ ..] => {
                push(b"%@", b"");
                run
            }
            _ => {
                push(segment, b"");
                continue;
            }
        };
        match low {
            None if run.is_empty() => {}
            None => push(high, run),
            Some(low) => {
                for run in run.chunk_by(|a, b| a.is_ascii() == b.is_ascii()) {
                    push(if run[0].is_ascii() { low } else { high }, run);
                }
            }
        }
    }
    (rewritten != text).then_some(rewritten)
}

#[cfg(test)]
mod tests {
    use super::{
        may_need_rewriting, message_text, rewrite_compound_text, rewrite_message, rewrite_reply,
    };
    use x11rb::{protocol::xproto::GetPropertyReply, x11_utils::TryParse as _};
    use xim::{CommitData, Feedback, PreeditDrawStatus, Request, XimWrite as _};
    use xim_ctext::compound_text_to_utf8;

    fn decoded(text: &[u8]) -> String {
        let rewritten = may_need_rewriting(text)
            .then(|| rewrite_compound_text(text))
            .flatten();
        compound_text_to_utf8(rewritten.as_deref().unwrap_or(text)).unwrap()
    }

    #[test]
    fn text_after_another_character_set_is_kept() {
        for (meaning, text, expected) in [
            ("あ1", &b"\x1b$(B$\"\x1b(B1"[..], &b"\x1b$(B$\"\x1b-A1"[..]),
            ("漢1", b"\x1b$(B4A\x1b(B1", b"\x1b$(B4A\x1b-A1"),
            (
                "买入 100 股",
                b"\x1b$(ABr\x1b$(BF~\x1b(B 100 \x1b$(B8T",
                b"\x1b$(ABr\x1b$(BF~\x1b-A 100 \x1b$(B8T",
            ),
            ("あ(B", b"\x1b$(B$\"\x1b(B(B", b"\x1b$(B$\"\x1b-A(B"),
            (
                "việt",
                b"vi\x1b%G\xe1\xbb\x87\x1b%@t",
                b"vi\x1b%G\xe1\xbb\x87\x1b%@\x1b-At",
            ),
            (
                "漢ế漢",
                b"\x1b$(B4A\x1b%G\xe1\xba\xbf\x1b%@4A",
                b"\x1b$(B4A\x1b%G\xe1\xba\xbf\x1b%@\x1b$(B4A",
            ),
            (
                "漢é1",
                b"\x1b$(B4A\xe9\x1b(B1",
                b"\x1b$(B4A\x1b-A\xe9\x1b-A1",
            ),
            (
                "漢ą漢1ą",
                b"\x1b$(B4A\x1b-B\xb14A\x1b(B1\xb1",
                b"\x1b$(B4A\x1b-B\xb1\x1b$(B4A\x1b-B1\xb1",
            ),
            (
                "你ếé",
                b"\x1b$(ADc\x1b%G\xe1\xba\xbf\x1b%@\xe9",
                b"\x1b$(ADc\x1b%G\xe1\xba\xbf\x1b%@\x1b-A\xe9",
            ),
            (
                "漢1ế1",
                b"\x1b$(B4A\x1b(B1\x1b%G\xe1\xba\xbf\x1b%@1",
                b"\x1b$(B4A\x1b-A1\x1b%G\xe1\xba\xbf\x1b%@\x1b-A1",
            ),
        ] {
            assert!(may_need_rewriting(text), "{meaning}");
            assert_eq!(decoded(text), meaning);
            assert_eq!(
                rewrite_compound_text(text).as_deref(),
                Some(expected),
                "{meaning}"
            );
        }
    }

    #[test]
    fn text_the_client_decodes_correctly_is_left_alone() {
        for (meaning, text) in [
            ("", &b""[..]),
            ("(B)", b"(B)"),
            ("ひらがな", b"\x1b$(B$R$i$,$J"),
            ("你好", b"\x1b$(ADc\x1b$(B9%"),
            ("ą1", b"\x1b-B\xb11"),
            ("漢🙂", b"\x1b$(B4A\x1b%G\xf0\x9f\x99\x82\x1b%@"),
        ] {
            assert_eq!(rewrite_compound_text(text), None, "{meaning}");
            assert_eq!(decoded(text), meaning);
        }
    }

    #[test]
    fn every_order_of_character_sets_keeps_its_text() {
        let mut texts = vec![(Vec::new(), String::new(), "4A", "±")];
        for _ in 0..5 {
            texts = texts
                .iter()
                .flat_map(|(bytes, meaning, low, high)| {
                    [
                        (&b"\x1b(B"[..], "", "4A", *high),
                        (b"\x1b$(B", "", "漢", *high),
                        (b"\x1b$(A", "", "戳", *high),
                        (b"\x1b-A\xb1", "±", *low, "±"),
                        (b"\x1b-B\xb1", "ą", *low, "ą"),
                        (b"\x1b%G\xe1\xba\xbf\x1b%@", "ế", *low, *high),
                        (b"4A", *low, *low, *high),
                        (b"\xb1", *high, *low, *high),
                    ]
                    .map(|(piece, text, low, high)| {
                        let bytes = [bytes.as_slice(), piece].concat();
                        (bytes, format!("{meaning}{text}"), low, high)
                    })
                })
                .collect();
            for (bytes, meaning, ..) in &texts {
                assert_eq!(decoded(bytes), *meaning, "{}", bytes.escape_ascii());
            }
        }
    }

    #[test]
    fn only_the_text_of_a_message_changes() {
        let bytes = |request: &Request| {
            let mut bytes = vec![0; request.size()];
            xim::write(request, &mut bytes);
            bytes
        };
        let commit = |text: &[u8]| Request::Commit {
            input_method_id: 1,
            input_context_id: 2,
            data: CommitData::Chars {
                commited: text.to_vec(),
                syncronous: false,
            },
        };
        let preedit = |text: &[u8]| Request::PreeditDraw {
            input_method_id: 1,
            input_context_id: 2,
            caret: 2,
            chg_first: 0,
            chg_length: 1,
            status: PreeditDrawStatus::empty(),
            preedit_string: text.to_vec(),
            feedbacks: vec![Feedback::UNDERLINE; 2],
        };
        for request in [&commit as &dyn Fn(&[u8]) -> Request, &preedit] {
            assert_eq!(
                rewrite_message(&bytes(&request(b"\x1b$(B$\"\x1b(B1"))),
                Some(bytes(&request(b"\x1b$(B$\"\x1b-A1")))
            );
            assert_eq!(rewrite_message(&bytes(&request(b"\x1b$(B$\""))), None);
            for text in [&b""[..], b"a", b"\x1b$(B$\"\x1b(B1"] {
                assert_eq!(message_text(&bytes(&request(text))), Some(text));
            }
            assert_eq!(message_text(&bytes(&request(b"abc"))[..13]), None);
        }
        let mut long = b"\x1b%G\x1b%@".to_vec();
        long.resize(u16::MAX as usize, b'a');
        assert_eq!(rewrite_message(&bytes(&commit(&long))), None);
        let sync = Request::Sync {
            input_method_id: 1,
            input_context_id: 2,
        };
        for message in [&bytes(&sync)[..], b""] {
            assert_eq!(message_text(message), None);
            assert_eq!(rewrite_message(message), None);
        }
    }

    #[test]
    fn a_rewritten_reply_parses() {
        let request = Request::Commit {
            input_method_id: 1,
            input_context_id: 2,
            data: CommitData::Chars {
                commited: b"\x1b$(B4A\x1b%G\xe1\xba\xbf\x1b%@4A".to_vec(),
                syncronous: false,
            },
        };
        let mut message = vec![0; request.size()];
        xim::write(&request, &mut message);
        let mut reply = vec![1, 8, 7, 0];
        for field in [
            message.len() as u32 / 4,
            31,
            0,
            message.len() as u32,
            0,
            0,
            0,
        ] {
            reply.extend_from_slice(&field.to_ne_bytes());
        }
        reply.extend_from_slice(&message);

        let rewritten = rewrite_reply(&reply).unwrap();
        let (parsed, rest) = GetPropertyReply::try_parse(&rewritten).unwrap();
        assert!(rest.is_empty());
        assert_eq!((parsed.format, parsed.sequence), (8, 7));
        assert_eq!(parsed.value, rewrite_message(&message).unwrap());

        assert_eq!(rewrite_reply(&reply[..32]), None);
        reply[32] = 60;
        assert_eq!(rewrite_reply(&reply), None);
    }
}
