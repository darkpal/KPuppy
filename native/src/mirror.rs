//! Website session for the owner's mirror. No password on disk, same-origin navigation,
//! no cookies on CDN requests. Only persistent, unexpired cookies survive exit.
use crate::confirmation::{self, Prompt};
use crate::kinopub::BASE_URL;
use crate::net::{Body, NetError, Request, Response};
use std::{
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;
enum Step {
    Confirm(Arc<Web>, Prompt, bool),
    Ready(Arc<Web>),
}
type Error = &'static str;
const OFF: Error = "Нет ответа от зеркала. Проверьте сеть и повторите вход.";
const AUTH: Error = "Сайт не подтвердил вход. Проверьте данные или войдите на сайте для проверки аккаунта.";
const FILE: &str = "mirror-cookies.jsonl";
fn valid(s: &str) -> bool {
    let parts = s.split('.').collect::<Vec<_>>();
    s.len() <= 38
        && parts.len() >= 2
        && parts.last().unwrap().len() >= 2
        && parts.last().unwrap().bytes().all(|c| c.is_ascii_alphabetic())
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 63
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
pub fn host(dir: &Option<PathBuf>) -> String {
    dir.as_ref()
        .and_then(|d| std::fs::read_to_string(d.join("mirror-domain")).ok())
        .filter(|s| valid(s))
        .unwrap_or_default()
}
pub struct Web {
    origin: String,
    agent: ureq::Agent,
    path: Option<PathBuf>,
    active: Mutex<bool>,
    csrf: Mutex<String>,
}
fn csrf(html: &str) -> Option<&str> {
    html.split_once("name=\"csrf-token\" content=\"")?
        .1
        .split_once('"')
        .map(|x| x.0)
        .filter(|s| !s.is_empty() && s.len() < 1024)
}
fn allowed(url: &str) -> bool {
    url.strip_prefix(BASE_URL).is_some_and(|s| s.starts_with("/v1/") && !s.contains("..") && !s.contains('\\'))
}
fn check_user(r: ureq::Response) -> bool {
    if r.status() != 200 {
        return false;
    }
    let v: serde_json::Value = serde_json::from_reader(r.into_reader().take(524288)).unwrap_or_default();
    v["status"] == 200 && v["user"].is_object()
}
impl Web {
    fn open(dir: Option<PathBuf>, restore: bool) -> Arc<Self> {
        let domain = host(&dir);
        let origin = format!("https://{domain}");
        let path = dir.map(|d| d.join(format!("{domain}-{FILE}")));
        #[allow(deprecated)]
        let jar = if restore {
            path.as_ref()
                .and_then(|p| std::fs::File::open(p).ok())
                .and_then(|f| cookie_store::CookieStore::load_json(std::io::BufReader::new(f)).ok())
        } else {
            None
        }
        .unwrap_or_default();
        let agent = ureq::AgentBuilder::new()
            .cookie_store(jar)
            .redirects(0)
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(22))
            .tls_connector(crate::net::Handshake::within(Duration::from_secs(10)))
            .build();
        Arc::new(Self { origin, agent, path, active: Mutex::new(true), csrf: Mutex::new(String::new()) })
    }
    pub fn clear(&self) {
        let mut enabled = self.active.lock().unwrap();
        *enabled = false;
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(p);
        }
    }
    fn save(&self) {
        use std::os::unix::fs::OpenOptionsExt;
        let enabled = self.active.lock().unwrap();
        if !*enabled {
            return;
        }
        let Some(p) = &self.path else { return };
        let tmp = p.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp) {
            #[allow(deprecated)]
            let saved = self.agent.cookie_store().save_json(&mut f).is_ok();
            if saved && f.sync_all().is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }
    fn page(&self, route: &str) -> Result<String, Error> {
        let r = self.agent.get(&format!("{}{route}", self.origin)).call().map_err(|_| OFF)?;
        let mut html = String::new();
        r.into_reader().take(2_000_000).read_to_string(&mut html).map_err(|_| OFF)?;
        if let Some(value) = csrf(&html) {
            *self.csrf.lock().unwrap() = value.to_owned();
        }
        Ok(html)
    }
    fn verify(&self) -> Result<(), Error> {
        match self.agent.get(&format!("{}/v1/user", self.origin)).call() {
            Ok(r) => {
                if check_user(r) {
                    Ok(())
                } else {
                    Err(AUTH)
                }
            }
            Err(ureq::Error::Status(_, _)) => Err(AUTH),
            Err(_) => Err(OFF),
        }
    }
    fn connect(
        dir: Option<PathBuf>,
        domain: String,
        credentials: Option<(String, Zeroizing<String>)>,
    ) -> Result<Step, Error> {
        if !valid(&domain) {
            return Err("Укажите адрес зеркала");
        }
        let client = Self::open(dir, credentials.is_none());
        if client.origin != format!("https://{domain}") {
            return Err("Адрес изменился. Откройте вход заново.");
        }
        if let Some((user, password)) = credentials {
            let page = client.page("/user/login")?;
            if !page.contains("action=\"/user/login\"") {
                return Err(AUTH);
            }
            let token = csrf(&page).ok_or(AUTH)?;
            let result = client.agent.post(&format!("{}/user/login", client.origin)).send_form(&[
                ("_csrf", token),
                ("login-form[rememberMe]", "1"),
                ("login-form[login]", user.trim()),
                ("login-form[password]", password.as_str()),
            ]);
            drop(password);
            return Self::after_form(client, result, false);
        }
        Self::finish(client)
    }
    fn after_form(client: Arc<Web>, result: Result<ureq::Response, ureq::Error>, second: bool) -> Result<Step, Error> {
        let r = match result {
            Ok(r) | Err(ureq::Error::Status(422, r)) => r,
            Err(ureq::Error::Transport(_)) => return Err(OFF),
            _ => return Err(AUTH),
        };
        // Test the receipt before downloading the authenticated home page.
        if (301..=303).contains(&r.status()) && client.verify().is_ok() {
            let _ = client.page("/");
            client.save();
            return Ok(Step::Ready(client));
        }
        if let Some(prompt) = confirmation::follow(&client.origin, &client.agent, r)? {
            return Ok(Step::Confirm(client, prompt, second));
        }
        Self::finish(client)
    }
    fn finish(client: Arc<Web>) -> Result<Step, Error> {
        // The front page lets Yii re-establish a session from its own remember-me cookie.
        let _ = client.page("/");
        client.verify()?;
        client.save();
        Ok(Step::Ready(client))
    }
    pub fn send(&self, q: &Request) -> Result<Response, NetError> {
        if !allowed(&q.url) || q.bearer.is_some() || !*self.active.lock().unwrap() {
            return Err(NetError::Connection("mirror origin or session".into()));
        }
        let start = Instant::now();
        let mut call = self
            .agent
            .request(q.method, &format!("{}{}", self.origin, &q.url[BASE_URL.len()..]))
            .set("Accept", "application/json");
        if q.method == "POST" {
            let csrf = self.csrf.lock().unwrap();
            if !csrf.is_empty() {
                call = call.set("X-CSRF-Token", &csrf).set("X-Requested-With", "XMLHttpRequest");
            }
        }
        let raw = match &q.body {
            None => call.call(),
            Some(Body::Form(s)) => call.set("Content-Type", "application/x-www-form-urlencoded").send_string(s),
            Some(Body::Json(s)) => call.set("Content-Type", "application/json").send_string(s),
            Some(Body::Other(t, s)) => call.set("Content-Type", t).send_string(s),
        };
        let r = match raw {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(_) => return Err(NetError::Connection("mirror unavailable".into())),
        };
        let status = r.status();
        if r.header("Set-Cookie").is_some() && status < 400 {
            self.save();
        }
        let mut body = Vec::new();
        r.into_reader().take(16_777_217).read_to_end(&mut body).map_err(|_| NetError::Timeout)?;
        if body.len() > 16_777_216 {
            return Err(NetError::TooLarge);
        }
        Ok(Response { status, body, elapsed: start.elapsed() })
    }
}

use crate::{
    browse_ui::Painter,
    input::Button,
    text::{MEDIUM, REGULAR},
    theme,
};
const ROWS: [&str; 4] = ["1234567890@.", "qwertyuiop-_", "asdfghjkl+!?", "zxcvbnm#%&*="];
const OTHER: [&str; 4] = [r#"!@#$%^&*()_+"#, "-=[]{};:'\x22,.", r#"/?\|<>~`  № "#, "1234567890@."];
pub struct Form {
    domain: String,
    editing: bool,
    settings: bool,
    confirm: bool,
    pub cancel: bool,
    pub changed: bool,
    dir: Option<PathBuf>,
    user: String,
    pass: Zeroizing<String>,
    secret: bool,
    shift: bool,
    symbols: bool,
    col: usize,
    row: usize,
    message: Error,
    challenge: Option<(Arc<Web>, Prompt)>,
    pending: Option<std::sync::mpsc::Receiver<Result<Step, Error>>>,
}
impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Login form")
    }
}
impl Form {
    pub fn new(dir: Option<PathBuf>) -> Self {
        let domain = host(&dir);
        let first = domain.is_empty();
        let restore =
            dir.as_ref().is_some_and(|d| d.join(format!("{domain}-{FILE}")).metadata().is_ok_and(|m| m.len() > 0));
        let mut f = Form {
            editing: first,
            domain,
            settings: false,
            confirm: false,
            cancel: false,
            changed: false,
            dir,
            user: String::new(),
            pass: Zeroizing::new(String::new()),
            secret: false,
            shift: false,
            symbols: false,
            col: 0,
            row: 1,
            message: "",
            challenge: None,
            pending: None,
        };
        if restore {
            f.start(None)
        }
        f
    }
    pub fn editor(dir: Option<PathBuf>) -> Self {
        let mut f = Self::new(None);
        f.domain = host(&dir);
        f.dir = dir;
        f.editing = true;
        f.settings = true;
        f
    }
    pub fn back(&mut self) -> bool {
        if self.pending.is_some() {
            return true;
        }
        if self.challenge.take().is_some() {
            self.pass = Zeroizing::new(String::new());
            self.message = "";
            self.secret = true;
            return true;
        }
        if self.settings {
            self.cancel = true;
            return true;
        }
        if self.editing {
            if host(&self.dir).is_empty() {
                return false;
            }
            self.domain = host(&self.dir);
            self.editing = false;
            self.confirm = false;
            self.message = "";
            return true;
        }
        false
    }
    fn begin_edit(&mut self) {
        self.challenge = None;
        self.user.clear();
        self.pass = Zeroizing::new(String::new());
        self.editing = true;
        self.confirm = false;
        self.row = 0;
        self.col = 0;
        self.symbols = false;
        self.secret = false;
        self.message = "";
        self.shift = false;
    }
    fn save_domain(&mut self) {
        let target = self.domain.trim().trim_start_matches("https://").trim_end_matches('/').to_ascii_lowercase();
        if !valid(&target) {
            self.message = "Нужен только домен, например example.org";
            return;
        }
        if target == host(&self.dir) {
            self.back();
            return;
        }
        if !self.confirm {
            self.confirm = true;
            self.row = 4;
            self.col = 10;
            self.message = "Нажмите «Подтвердить» или синюю кнопку ещё раз.";
            return;
        }
        let Some(dir) = &self.dir else {
            self.message = "Нет постоянного хранилища";
            return;
        };
        let temp = dir.join("mirror-domain.new");
        let path = dir.join("mirror-domain");
        let _ = std::fs::remove_file(&temp);
        if std::fs::File::create_new(&temp)
            .and_then(|mut f| {
                use std::io::Write;
                f.write_all(target.as_bytes())?;
                f.sync_all()
            })
            .and_then(|_| std::fs::rename(temp, path))
            .is_err()
        {
            self.message = "Не удалось сохранить адрес";
            return;
        }
        let _ = std::fs::remove_file(dir.join(format!("{target}-{FILE}")));
        self.changed = true;
    }
    fn start(&mut self, cred: Option<(String, Zeroizing<String>)>) {
        let dir = self.dir.clone();
        let domain = self.domain.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.pending = Some(rx);
        self.message = "Проверяем вход…";
        std::thread::spawn(move || {
            let _ = tx.send(Web::connect(dir, domain, cred));
        });
    }
    pub fn poll(&mut self) -> Option<Arc<Web>> {
        use std::sync::mpsc::TryRecvError;
        let r = self.pending.as_ref()?.try_recv();
        if matches!(r, Err(TryRecvError::Empty)) {
            return None;
        }
        self.pending = None;
        match r {
            Ok(Ok(Step::Ready(client))) => Some(client),
            Ok(Ok(Step::Confirm(client, prompt, retry))) => {
                self.challenge = Some((client, prompt));
                self.pass = Zeroizing::new(String::new());
                self.secret = true;
                self.shift = false;
                self.symbols = false;
                self.col = 0;
                self.row = 0;
                self.message = if retry {
                    "Подтверждение не принято. Проверьте код."
                } else {
                    "Введите код из письма и нажмите синюю кнопку."
                };
                None
            }
            other => {
                self.message = match other {
                    Ok(Err(message)) => message,
                    _ => OFF,
                };
                None
            }
        }
    }
    fn symbol(&self, row: usize, col: usize) -> char {
        let ch = if self.symbols { OTHER } else { ROWS }[row].chars().nth(col).unwrap_or(' ');
        if self.shift { ch.to_ascii_uppercase() } else { ch }
    }
    fn edit(&mut self) -> &mut String {
        if self.editing {
            &mut self.domain
        } else if self.secret {
            &mut self.pass
        } else {
            &mut self.user
        }
    }
    fn submit(&mut self) {
        if self.editing {
            self.save_domain();
            return;
        }
        if let Some((client, prompt)) = self.challenge.take() {
            if self.pass.trim().is_empty() {
                self.challenge = Some((client, prompt));
                self.message = "Введите код из письма.";
                return;
            }
            let code = std::mem::take(&mut self.pass);
            let (tx, rx) = std::sync::mpsc::channel();
            self.pending = Some(rx);
            self.message = "Проверяем код…";
            std::thread::spawn(move || {
                let result = client.agent.post(prompt.action.as_str()).send_form(&prompt.fields(code.trim()));
                drop(code);
                let _ = tx.send(Web::after_form(client, result, true));
            });
            return;
        }
        if self.user.trim().is_empty() {
            self.secret = false;
            self.message = "Введите логин или адрес почты";
            return;
        }
        if !self.secret || self.pass.is_empty() {
            self.secret = true;
            self.row = 0;
            self.col = 0;
            self.row = 1;
            self.shift = false;
            self.symbols = false;
            self.message = "Введите пароль";
            return;
        }
        let pass = std::mem::take(&mut self.pass);
        self.start(Some((self.user.clone(), pass)));
    }
    pub fn key(&mut self, b: Button) {
        if self.pending.is_some() {
            return;
        }
        let last = if self.editing || self.challenge.is_some() { 4 } else { 5 };
        if self.row == 5 && b == Button::Ok {
            self.begin_edit();
            return;
        }
        self.message = "";
        if !(b == Button::Blue || (b == Button::Ok && self.row == 4 && self.col >= 10)) {
            self.confirm = false;
        }
        match b {
            Button::Left => self.col = (self.col + if self.row == 4 { 10 } else { 11 }) % 12,
            Button::Right => self.col = (self.col + if self.row == 4 { 2 } else { 1 }) % 12,
            Button::Up => self.row = if self.row == 0 { last } else { self.row - 1 },
            Button::Down => self.row = if self.row >= last { 0 } else { self.row + 1 },
            Button::Red => {
                self.edit().pop();
            }
            Button::Green => self.shift = !self.shift,
            Button::Yellow if self.challenge.is_some() => {
                self.pass = Zeroizing::new(String::new());
            }
            Button::Yellow if self.editing => self.domain.clear(),
            Button::Yellow => self.secret = !self.secret,
            Button::ChannelUp if !self.editing => self.begin_edit(),
            Button::Blue => self.submit(),
            Button::Ok if self.row == 4 => match self.col / 2 {
                0 => self.shift = !self.shift,
                1 => self.symbols = !self.symbols,
                2 if self.editing && self.domain.len() <= 34 => self.domain.push_str(".com"),
                2 if !self.editing && self.edit().len() < 128 => self.edit().push(' '),
                2 => {}
                3 => {
                    self.edit().pop();
                }
                4 if self.challenge.is_some() => {
                    self.pass = Zeroizing::new(String::new());
                }
                4 if self.editing => self.domain.clear(),
                4 => self.secret = !self.secret,
                _ => self.submit(),
            },
            Button::Ok => {
                let c = self.symbol(self.row, self.col);
                if (self.editing && self.domain.len() < 38) || (!self.editing && self.edit().len() < 128) {
                    self.edit().push(c);
                }
            }
            _ => {}
        }
    }
    pub fn pointer(&mut self, x: f32, y: f32, click: bool) {
        if self.pending.is_some() {
            return;
        }
        if !self.editing && self.challenge.is_none() && (1190.0..1680.0).contains(&x) && (50.0..148.0).contains(&y) {
            self.row = 5;
            if click {
                self.begin_edit();
            }
            return;
        }
        if (240.0..1680.0).contains(&x) && (395.0..855.0).contains(&y) {
            self.col = ((x - 240.) / 120.) as usize;
            self.row = ((y - 395.) / 92.) as usize;
            if click {
                self.key(Button::Ok)
            }
        } else if click
            && self.challenge.is_none()
            && !self.editing
            && (240.0..1680.0).contains(&x)
            && (170.0..355.0).contains(&y)
        {
            self.secret = y >= 263.;
            self.row = 1;
            self.col = 0;
        }
    }
    pub fn draw(&self, p: &mut Painter) {
        use theme::*;
        let title = if self.editing {
            "Адрес зеркала"
        } else if self.challenge.is_some() {
            "Подтверждение входа"
        } else {
            "Вход в KinoPub"
        };
        p.text_box(MEDIUM, 48., 62., 240., 42., title, TEXT, 935.);
        if !self.editing && self.challenge.is_none() {
            p.round_rect(1190., 50., 490., 96., 19., if self.row == 5 { ACCENT } else { RAISED_HI });
            p.text_centred(MEDIUM, 30., 96., 1435., 50., "Сменить зеркало   CH+", TEXT);
        }
        let hint = if self.editing {
            "Введите домен из личного кабинета KinoPub. HTTPS добавится автоматически.".into()
        } else {
            format!("https://{}", self.domain)
        };
        let size = if p.measure(REGULAR, 27., &hint) > 925. && !self.editing { 20. } else { 27. };
        p.text_box(REGULAR, size, 40., 240., 109., &hint, TEXT_2, if self.editing { 1440. } else { 925. });
        if self.editing {
            p.round_rect(240., 176., 1440., 105., 18., RAISED_HI);
            p.text_box(REGULAR, 34., 50., 270., 202., "https://", TEXT_2, 148.);
            let mut shown = self.domain.clone();
            while !shown.is_empty() && p.measure(MEDIUM, 38., &shown) > 1180. {
                shown.remove(0);
            }
            let visible = if shown.is_empty() { "домен зеркала" } else { shown.as_str() };
            p.text_box(MEDIUM, 38., 52., 415., 201., visible, if shown.is_empty() { TEXT_3 } else { TEXT }, 1230.);
            p.text_box(
                REGULAR,
                26.,
                40.,
                242.,
                305.,
                if self.confirm {
                    "Проверьте адрес. При смене зеркала потребуется новый вход."
                } else {
                    "Укажите только домен. Не вводите пароль на незнакомом сайте."
                },
                TEXT_2,
                1440.,
            );
        } else if let Some((_, prompt)) = &self.challenge {
            p.text_box(MEDIUM, 34., 50., 240., 178., &prompt.heading, TEXT, 1440.);
            p.round_rect(240., 245., 1440., 92., 16., RAISED_HI);
            p.rect(240., 245., 6., 92., ACCENT);
            p.text_box(REGULAR, 27., 40., 265., 270., "Код из письма", TEXT_2, 335.);
            let mask = "• ".repeat(self.pass.chars().count().min(24));
            p.text_box(MEDIUM, 38., 52., 610., 263., &mask, TEXT, 1040.);
        } else {
            let mask = "•".repeat(self.pass.chars().count().min(64));
            for (i, (label, value)) in [("Логин или почта", self.user.as_str()), ("Пароль", &mask)].iter().enumerate()
            {
                let y = 172. + i as f32 * 92.;
                let active = self.secret == (i == 1);
                p.round_rect(240., y, 1440., 80., 14., if active { RAISED_HI } else { CHIP });
                if active {
                    p.rect(240., y, 6., 80., ACCENT)
                }
                p.text_box(REGULAR, 26., 36., 265., y + 22., label, TEXT_2, 300.);
                p.text_box(MEDIUM, 32., 42., 585., y + 18., value, TEXT, 1060.);
            }
        }
        for row in 0..5 {
            let span = if row == 4 { 2 } else { 1 };
            for col in (0..12).step_by(span) {
                let x = 240. + col as f32 * 120.;
                let y = 395. + row as f32 * 92.;
                let w = 120. * span as f32 - 9.;
                let selected = self.row == row && self.col / span == col / span;
                let label = if row == 4 {
                    [
                        if self.shift { "abc" } else { "ABC" },
                        "#+=",
                        if self.editing { ".com" } else { "Пробел" },
                        "Стереть",
                        if self.editing || self.challenge.is_some() { "Очистить" } else { "Поле" },
                        if self.editing {
                            if self.confirm { "Подтвердить" } else { "Сохранить" }
                        } else if self.challenge.is_some() {
                            "Подтвердить"
                        } else if self.secret {
                            "Войти"
                        } else {
                            "Далее"
                        },
                    ][col / 2]
                        .to_owned()
                } else {
                    self.symbol(row, col).to_string()
                };
                let primary = row == 4 && col == 10;
                let highlight = selected && self.pending.is_none();
                let bg = if highlight {
                    ACCENT
                } else if primary {
                    TEXT
                } else if row == 4 || row == 0 {
                    RAISED_HI
                } else {
                    RAISED
                };
                p.round_rect(x, y, w, 82., 15., bg);
                p.text_centred(
                    MEDIUM,
                    if row == 4 { 26. } else { 36. },
                    82.,
                    x + w / 2.,
                    y,
                    &label,
                    if primary && !highlight { ON_WHITE } else { TEXT },
                );
            }
        }
        p.text_box(REGULAR, 26., 38., 240., 880., self.message, ATTENTION, 1460.);
        if self.editing {
            p.text_box(
                REGULAR,
                24.,
                36.,
                240.,
                945.,
                "Жёлтая — очистить     Синяя — сохранить     Назад — отменить",
                TEXT_2,
                1440.,
            );
        } else {
            p.text_box(
                REGULAR,
                23.,
                34.,
                240.,
                945.,
                if self.challenge.is_some() {
                    "Красная — стереть     Жёлтая — очистить     Синяя — подтвердить     Назад — к логину"
                } else {
                    "Красная — стереть     Зелёная — регистр     Жёлтая — сменить поле     Синяя — далее / войти"
                },
                TEXT_2,
                1450.,
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_host() {
        assert!(valid("video.example.org"));
        for s in ["a@b.org", "https://x.com", "localhost", "x.com/page", "x.net:80", "127.0.0.1", "-name.net"] {
            assert!(!valid(s))
        }
    }
    #[test]
    fn confined() {
        assert!(allowed("https://api.service-kp.com/v1/user"));
        for bad in [
            "http://api.service-kp.com/v1/user",
            "https://api.service-kp.com.example.org/v1/user",
            "https://api.service-kp.com/v1/../admin",
            "https://other.example.org/v1/items",
        ] {
            assert!(!allowed(bad))
        }
    }
    #[test]
    fn qwerty_and_shortcuts() {
        let mut f = Form::new(None);
        assert!(f.editing);
        for col in 0..6 {
            f.col = col;
            f.key(Button::Ok);
        }
        assert_eq!(f.domain, "qwerty");
        f.key(Button::Yellow);
        assert!(f.domain.is_empty());
        f.editing = false;
        f.row = 4;
        f.col = 0;
        f.key(Button::Right);
        assert_eq!(f.col, 2);
        f.key(Button::Down);
        assert_eq!(f.row, 5);
        f.key(Button::Ok);
        assert!(f.editing);
        f.editing = false;
        f.pointer(1430., 95., true);
        assert!(f.editing);
    }
    #[test]
    fn form_input() {
        let mut f = Form::new(None);
        f.editing = false;
        f.pointer(246., 587., true);
        assert_eq!(f.user, "a");
        f.key(Button::Blue);
        f.key(Button::Green);
        f.pointer(246., 587., true);
        assert_eq!(f.pass.as_str(), "A");
        assert_eq!(format!("{:?}", f), "Login form");
        f.key(Button::Red);
        assert!(f.pass.is_empty());
    }
    #[test]
    fn token() {
        assert_eq!(csrf(r#"<meta name="csrf-token" content="example">"#), Some("example"));
    }
}
#[cfg(test)]
mod isolation {
    use super::*;
    #[test]
    fn change_requires_confirmation_and_clears_input() {
        let tmp = std::env::temp_dir().join(format!("mirror-test-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let dir = Some(tmp.clone());
        let mut f = Form::new(dir.clone());
        f.user.push_str("example");
        f.pass.push_str("test");
        f.begin_edit();
        assert!(f.user.is_empty() && f.pass.is_empty());
        f.domain = "mirror.example.org".into();
        f.submit();
        assert!(!f.changed);
        f.submit();
        assert!(f.changed);
        assert_eq!(host(&dir), "mirror.example.org");
        std::fs::remove_dir_all(tmp).unwrap();
    }
}

#[test]
#[allow(deprecated)]
fn persistent_only_and_scoped_to_website() {
    let dir = std::env::temp_dir().join(format!("kp-cookie-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = cookie_store::CookieStore::default();
    std::fs::write(dir.join("mirror-domain"), &BASE_URL[8..]).unwrap();
    let home = format!("{BASE_URL}/").parse().unwrap();
    store.parse("example_session=temporary; HttpOnly; Path=/", &home).unwrap();
    store.parse("example_remember=active; HttpOnly; Max-Age=600; Path=/", &home).unwrap();
    let client = Web {
        agent: ureq::AgentBuilder::new().cookie_store(store).build(),
        origin: BASE_URL.into(),
        active: Mutex::new(true),
        csrf: Mutex::new(String::new()),
        path: Some(dir.join(format!("{}-{FILE}", host(&Some(dir.clone()))))),
    };
    client.save();
    let again = Web::open(Some(dir.clone()), true);
    assert_eq!(
        again.agent.cookie_store().get_request_values(&home).collect::<Vec<_>>(),
        [("example_remember", "active")]
    );
    let other = "https://other.example.org/".parse().unwrap();
    assert_eq!(again.agent.cookie_store().get_request_values(&other).count(), 0);
    again.clear();
    assert_eq!(Web::open(Some(dir.clone()), true).agent.cookie_store().get_request_values(&home).count(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}
