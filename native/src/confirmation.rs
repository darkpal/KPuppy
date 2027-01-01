//! Interactive, same-origin HTML email confirmation for the TV login screen.
//! No external browser state, redirects with POST replay, or JS execution.
use scraper::{Html, Selector};
use std::io::Read;
use url::Url;
pub type Error = &'static str;
pub const UNSUPPORTED: Error = "Сайт запросил неподдерживаемый способ входа. Вернитесь назад.";
const NETWORK: Error = "Нет ответа от сайта. Повторите вход.";
const ORIGIN: Error = "Остановлен переход на другой сайт. Проверьте адрес зеркала.";
pub struct Prompt {
    pub action: Url,
    hidden: Vec<(String, String)>,
    field: String,
    pub heading: String,
}
impl Prompt {
    pub fn fields<'a>(&'a self, code: &'a str) -> Vec<(&'a str, &'a str)> {
        let mut v = self.hidden.iter().map(|(n, x)| (n.as_str(), x.as_str())).collect::<Vec<_>>();
        v.push((&self.field, code));
        v
    }
}
fn local(origin: &str, base: &Url, target: &str) -> Result<Url, Error> {
    let next = base.join(target).map_err(|_| ORIGIN)?;
    if next.scheme() != "https"
        || next.origin().ascii_serialization() != origin
        || !next.username().is_empty()
        || next.password().is_some()
    {
        return Err(ORIGIN);
    }
    Ok(next)
}
fn parse(origin: &str, page: &Url, body: &str) -> Result<Option<Prompt>, Error> {
    let doc = Html::parse_document(body);
    let select = |s| Selector::parse(s).expect("constant selector");
    let forms = select("form");
    let inputs = select("input[name]");
    let caption = select("legend, h1, h2, label");
    for form in doc.select(&forms) {
        if !form.value().attr("method").unwrap_or("").eq_ignore_ascii_case("post") {
            continue;
        }
        let mut hidden = Vec::new();
        let mut visible = Vec::new();
        let mut has_password = false;
        for i in form.select(&inputs) {
            let get = |key| i.value().attr(key).unwrap_or("");
            if i.value().attr("disabled").is_some() {
                continue;
            }
            let name = get("name");
            if name.is_empty() {
                continue;
            }
            match get("type").to_ascii_lowercase().as_str() {
                "hidden" => hidden.push((name.to_owned(), get("value").to_owned())),
                "password" if get("autocomplete") != "one-time-code" => has_password = true,
                "" | "text" | "tel" | "number" | "password" => {
                    visible.push((name, get("autocomplete"), get("placeholder")))
                }
                _ => {}
            }
        }
        if has_password || visible.len() != 1 {
            continue;
        }
        let (field, auto, hint) = visible[0];
        let heading =
            form.select(&caption).flat_map(|x| x.text()).flat_map(str::split_whitespace).collect::<Vec<_>>().join(" ");
        let info = format!("{field} {auto} {hint} {heading}").to_lowercase();
        if !["код", "code", "otp", "pin", "2fa", "verify", "verification"].iter().any(|key| info.contains(key)) {
            continue;
        }
        let action = local(origin, page, form.value().attr("action").unwrap_or(""))?;
        let heading = if heading.is_empty() || heading.contains('@') || heading.chars().count() > 68 {
            "Подтвердите вход кодом из письма".to_owned()
        } else {
            heading
        };
        return Ok(Some(Prompt { action, field: field.to_owned(), hidden, heading }));
    }
    Ok(None)
}
pub fn follow(origin: &str, agent: &ureq::Agent, mut r: ureq::Response) -> Result<Option<Prompt>, Error> {
    for _ in 0..6 {
        let page = Url::parse(r.get_url()).map_err(|_| ORIGIN)?;
        local(origin, &page, "")?;
        match r.status() {
            301..=303 => {
                let url = local(origin, &page, r.header("Location").ok_or(UNSUPPORTED)?)?;
                r = agent.get(url.as_str()).call().map_err(|_| NETWORK)?;
            }
            200 | 422 => {
                let mut html = String::new();
                r.into_reader().take(2_000_000).read_to_string(&mut html).map_err(|_| NETWORK)?;
                return parse(origin, &page, &html);
            }
            _ => return Err(UNSUPPORTED),
        }
    }
    Err(UNSUPPORTED)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOT: &str = "https://example.org";
    #[test]
    fn same_site() {
        let u = Url::parse("https://example.org/user/login").unwrap();
        assert_eq!(local(ROOT, &u, "confirm").unwrap().path(), "/user/confirm");
        for bad in [
            "https://example.org.evil.test/",
            "//elsewhere.test/",
            "http://example.org/",
            "https://name@example.org/",
            "https://example.org:444/",
        ] {
            assert!(local(ROOT, &u, bad).is_err());
        }
    }
    #[test]
    fn renders_form() {
        let u = Url::parse("https://example.org/account/confirm").unwrap();
        let html = r#"<form method="post"><label>Код из письма</label><input name="_csrf" type="hidden" value="test&amp;test"><input name="check[code]" inputmode="numeric"></form>"#;
        let p = parse(ROOT, &u, html).unwrap().unwrap();
        assert_eq!(p.action, u);
        assert_eq!(p.heading, "Код из письма");
        assert_eq!(p.fields("0123"), vec![("_csrf", "test&test"), ("check[code]", "0123")]);
        assert!(parse(ROOT, &u, &html.replace("<form ", "<form action='//other.test' ")).is_err());
        assert!(
            parse(ROOT, &u, "<form method=post><input name=login><input name=password type=password></form>")
                .unwrap()
                .is_none()
        );
    }
}
