//! The sign-in screen's logic (src/hooks/useAuth.ts, src/screens/AuthScreen.tsx):
//! ask KinoPub for a device code, show it, and poll until the owner enters
//! it at kino.watch/device. Nothing here does I/O: requests are collected in
//! `wanted` and answers come back through `answer`.
//!
//! Differences from the web app the owner approved on 21 December
//! (native/STATUS.md): a QR code of the sign-in page beside the code; a new
//! code when the old one expires, instead of an error; and no network is not
//! an error that ends the sign-in: the request is repeated.

use crate::api::{Answer, Call, Data, Failure, Ticket};
use crate::kinopub::{DeviceCode, Poll, Tokens};

/// What the QR code opens when the server gives no page with the code in
/// it: the address the screen shows (authVisit).
pub const SIGN_IN_PAGE: &str = "https://kino.watch/device";

/// Seconds between attempts while the server cannot be reached.
pub const OFFLINE_RETRY: f64 = 5.0;
/// Seconds before asking again after the server refused to give a code.
pub const FAILED_RETRY: f64 = 30.0;

/// A QR code: `width` × `width` modules, dark ones true, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Qr {
    pub width: usize,
    pub dark: Vec<bool>,
}

impl Qr {
    pub fn new(text: &str) -> Option<Qr> {
        let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M).ok()?;
        let width = code.width();
        let dark = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
        Some(Qr { width, dark })
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dark.get(y * self.width + x).copied().unwrap_or(false)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Asking the server for a code.
    Starting,
    /// Showing the code and asking whether it has been entered.
    Code(DeviceCode),
    /// The server could not be reached; asked again at `retry_at`.
    Offline,
    /// The server refused; the text is for the journal. Asked again at
    /// `retry_at` or on OK.
    Failed(String),
    /// Signed in: the tokens are in `signed_in` for the app to keep.
    Done,
}

#[derive(Debug)]
pub struct Auth {
    pub form: Option<crate::mirror::Form>,
    pub phase: Phase,
    pub qr: Option<Qr>,
    /// The code on screen replaced one that expired.
    pub renewed: bool,
    /// Polls fail for lack of network while the code is shown.
    pub poll_offline: bool,
    /// Why the screen is shown, if not at first start ("sessionEnded").
    pub notice: Option<&'static str>,
    pub wanted: Vec<(Call, Ticket)>,
    /// Set once: the app saves them and registers the device.
    pub signed_in: Option<Tokens>,
    code_at: f64,
    next_poll: f64,
    polling: bool,
    requesting: bool,
    retry_at: f64,
    /// Lines for the journal (no codes or tokens).
    pub log: Vec<String>,
}

impl Auth {
    pub fn new(now: f64) -> Auth {
        let mut auth = Auth {
            form: None,
            phase: Phase::Starting,
            qr: None,
            renewed: false,
            poll_offline: false,
            notice: None,
            wanted: Vec::new(),
            signed_in: None,
            code_at: now,
            next_poll: f64::INFINITY,
            polling: false,
            requesting: false,
            retry_at: f64::INFINITY,
            log: Vec::new(),
        };
        auth.request_code();
        auth
    }

    fn request_code(&mut self) {
        if !self.requesting {
            self.requesting = true;
            self.wanted.push((Call::DeviceCode, Ticket::DeviceCode));
        }
    }

    /// OK on the screen: after a failure, asks again at once.
    pub fn retry_now(&mut self) {
        if matches!(self.phase, Phase::Offline | Phase::Failed(_)) {
            self.phase = Phase::Starting;
            self.request_code();
        }
    }

    /// Once a frame: polls when due, renews an expired code, retries.
    pub fn update(&mut self, now: f64) {
        match &self.phase {
            Phase::Code(code) => {
                if code.expires_in > 0 && now >= self.code_at + code.expires_in as f64 {
                    self.log.push("sign-in code expired; asking for a new one".into());
                    self.renew();
                } else if !self.polling && now >= self.next_poll {
                    self.polling = true;
                    self.wanted.push((Call::Poll(code.code.clone()), Ticket::Poll));
                }
            }
            Phase::Offline | Phase::Failed(_) if now >= self.retry_at => {
                self.phase = Phase::Starting;
                self.retry_at = f64::INFINITY;
                self.request_code();
            }
            _ => {}
        }
    }

    fn renew(&mut self) {
        self.renewed = true;
        self.phase = Phase::Starting;
        self.next_poll = f64::INFINITY;
        self.request_code();
    }

    /// Takes an answer meant for the sign-in; false for other tickets.
    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, now: f64) -> bool {
        match ticket {
            Ticket::DeviceCode => {
                self.requesting = false;
                match answer.as_deref() {
                    Ok(Data::DeviceCode(code)) => {
                        let url = if code.complete_uri.starts_with("https://") {
                            code.complete_uri.clone()
                        } else {
                            SIGN_IN_PAGE.to_owned()
                        };
                        self.qr = Qr::new(&url);
                        self.log.push(format!(
                            "sign-in code received: valid {} s, poll every {} s, page with the code {}",
                            code.expires_in,
                            code.interval,
                            if code.complete_uri.is_empty() { "not given" } else { "given" }
                        ));
                        self.phase = Phase::Code(code.clone());
                        self.code_at = now;
                        self.next_poll = now + code.interval as f64;
                        self.poll_offline = false;
                    }
                    Err(Failure::Offline(e)) => {
                        self.log.push(format!("no sign-in code: no connection ({e})"));
                        self.phase = Phase::Offline;
                        self.retry_at = now + OFFLINE_RETRY;
                    }
                    Err(e) => {
                        self.log.push(format!("no sign-in code: {e}"));
                        self.phase = Phase::Failed(e.to_string());
                        self.retry_at = now + FAILED_RETRY;
                    }
                    Ok(_) => {}
                }
                true
            }
            Ticket::Poll => {
                self.polling = false;
                let Phase::Code(code) = &self.phase else { return true };
                let interval = code.interval as f64;
                match answer.as_deref() {
                    Ok(Data::Poll(Poll::Pending)) => {
                        self.poll_offline = false;
                        self.next_poll = now + interval;
                    }
                    Ok(Data::Poll(Poll::Tokens(tokens))) => {
                        self.log.push("signed in".into());
                        self.signed_in = Some(tokens.clone());
                        self.phase = Phase::Done;
                    }
                    Ok(Data::Poll(Poll::Refused(error))) => {
                        // The server no longer knows the code (expired or
                        // declined): a new one, as when it runs out.
                        self.log.push(format!("sign-in code refused ({error}); asking for a new one"));
                        self.renew();
                    }
                    Err(Failure::Offline(_)) => {
                        self.poll_offline = true;
                        self.next_poll = now + interval.max(OFFLINE_RETRY);
                    }
                    _ => self.next_poll = now + interval,
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn code(expires_in: u32) -> Answer {
        Ok(Arc::new(Data::DeviceCode(DeviceCode {
            code: "dev123".into(),
            user_code: "ABCD12".into(),
            verification_uri: "https://kino.pub/device".into(),
            complete_uri: String::new(),
            expires_in,
            interval: 5,
        })))
    }

    fn poll(p: Poll) -> Answer {
        Ok(Arc::new(Data::Poll(p)))
    }

    fn calls(auth: &mut Auth) -> Vec<Call> {
        auth.wanted.drain(..).map(|(c, _)| c).collect()
    }

    #[test]
    fn shows_a_code_with_a_qr_and_polls_at_the_interval() {
        let mut auth = Auth::new(0.0);
        assert_eq!(calls(&mut auth), vec![Call::DeviceCode]);
        auth.answer(&Ticket::DeviceCode, &code(600), 1.0);
        assert!(matches!(&auth.phase, Phase::Code(c) if c.user_code == "ABCD12"));
        let qr = auth.qr.as_ref().unwrap();
        assert!(qr.width >= 21 && qr.is_dark(0, 0), "a finder pattern in the corner");
        auth.update(5.9);
        assert!(auth.wanted.is_empty());
        auth.update(6.0);
        assert_eq!(calls(&mut auth), vec![Call::Poll("dev123".into())]);
        auth.update(7.0);
        assert!(auth.wanted.is_empty(), "one poll at a time");
        auth.answer(&Ticket::Poll, &poll(Poll::Pending), 7.5);
        auth.update(12.4);
        assert!(auth.wanted.is_empty());
        auth.update(12.5);
        assert_eq!(calls(&mut auth).len(), 1);
        let tokens = Tokens { access: "a".into(), refresh: "r".into(), expires_in: 3600 };
        auth.answer(&Ticket::Poll, &poll(Poll::Tokens(tokens.clone())), 13.0);
        assert_eq!(auth.phase, Phase::Done);
        assert_eq!(auth.signed_in, Some(tokens));
        assert!(auth.log.iter().all(|l| !l.contains("ABCD12") && !l.contains("dev123")), "{:?}", auth.log);
    }

    #[test]
    fn an_expired_or_refused_code_is_replaced() {
        let mut auth = Auth::new(0.0);
        auth.wanted.clear();
        auth.answer(&Ticket::DeviceCode, &code(60), 0.0);
        auth.update(60.0);
        assert_eq!(calls(&mut auth), vec![Call::DeviceCode]);
        assert!(auth.renewed);
        assert_eq!(auth.phase, Phase::Starting);
        auth.answer(&Ticket::DeviceCode, &code(600), 61.0);
        auth.update(66.0);
        calls(&mut auth);
        auth.answer(&Ticket::Poll, &poll(Poll::Refused("expired_token".into())), 67.0);
        assert_eq!(calls(&mut auth), vec![Call::DeviceCode]);
    }

    #[test]
    fn no_network_is_retried_and_ok_retries_at_once() {
        let mut auth = Auth::new(0.0);
        auth.wanted.clear();
        auth.answer(&Ticket::DeviceCode, &Err(Failure::Offline("timeout".into())), 1.0);
        assert_eq!(auth.phase, Phase::Offline);
        auth.update(5.0);
        assert!(auth.wanted.is_empty());
        auth.update(6.0);
        assert_eq!(calls(&mut auth), vec![Call::DeviceCode]);
        auth.answer(&Ticket::DeviceCode, &Err(Failure::Http(500)), 7.0);
        assert!(matches!(auth.phase, Phase::Failed(_)));
        auth.retry_now();
        assert_eq!(calls(&mut auth), vec![Call::DeviceCode]);
        // A poll without network keeps the code and tries again later.
        auth.answer(&Ticket::DeviceCode, &code(600), 8.0);
        auth.update(13.0);
        calls(&mut auth);
        auth.answer(&Ticket::Poll, &Err(Failure::Offline("reset".into())), 13.5);
        assert!(auth.poll_offline && matches!(auth.phase, Phase::Code(_)));
        auth.update(18.5);
        assert_eq!(calls(&mut auth).len(), 1);
    }
}
