//! The birthdays page (BlindFB #95): `birthdays` lists today's and
//! upcoming birthdays (with a wish affordance on the rows that carry
//! an inline composer), and `birthday-wish` answers one of today's
//! birthdays from that page, the way the web flow does.
use crate::browser::{Browser, Tab};
use crate::cdp::Res;
use crate::daemon::{Daemon, Out};
use crate::ops::parse;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PAGE: &str = "https://www.facebook.com/events/birthdays/";

pub async fn birthdays(d: &Daemon, args: &[String], out: &Out) -> Res<()> {
    let a = parse(args, &[], &[])?;
    let n = a.n.unwrap_or(100);
    let b: Arc<Browser> = d.browser(out).await?;
    let t = b.acquire().await?;
    let r = async {
        b.goto(&t, PAGE).await?;
        let v = b
            .eval(&t, &format!("window.__fb.birthdays({n}).then(JSON.stringify)"))
            .await?;
        let v: Value =
            serde_json::from_str(v.as_str().unwrap_or("{}")).map_err(|e| e.to_string())?;
        if let Some(e) = v["err"].as_str() {
            return Err(e.to_string());
        }
        let mut printed = false;
        if let Some(rows) = v["rows"].as_array() {
            for row in rows {
                let f: Vec<String> = row
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|x| x.as_str().unwrap_or("").to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                if f.len() >= 4 {
                    out.line(crate::group_categories::tsv(&f));
                    printed = true;
                }
            }
        }
        if !printed {
            out.err(v["note"].as_str().unwrap_or("no birthdays"));
        }
        Ok(())
    }
    .await;
    b.release(t).await;
    r
}

/// Type text into the focused wish box, one CDP insert per line, the
/// way act::type_into does for the post composer.
async fn type_text(b: &Browser, t: &Tab, text: &str) -> Res<()> {
    for (k, l) in text.split('\n').enumerate() {
        if k > 0 {
            b.key(t, "Enter", "Enter", 13, 8).await?;
        }
        if !l.is_empty() {
            b.insert_text(t, l).await?;
        }
    }
    Ok(())
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn eval_obj(b: &Browser, t: &Tab, expr: String) -> Res<Value> {
    let v = b.eval(t, &expr).await?;
    let v: Value =
        serde_json::from_str(v.as_str().unwrap_or("{}")).map_err(|e| e.to_string())?;
    if let Some(e) = v["err"].as_str() {
        return Err(e.to_string());
    }
    Ok(v)
}

pub async fn birthday_wish(d: &Daemon, args: &[String], out: &Out) -> Res<()> {
    let a = parse(args, &[], &["dry"])?;
    let spec = a
        .pos
        .first()
        .ok_or("usage: birthday-wish <who> <message...> [--dry]")?
        .clone();
    let message = a.pos[1..].join(" ");
    if !a.flag("dry") && message.trim().is_empty() {
        return Err("usage: birthday-wish <who> <message...> [--dry]".into());
    }
    let b: Arc<Browser> = d.browser(out).await?;
    let gen0 = b.generation.load(std::sync::atomic::Ordering::SeqCst);
    // mutations hold the shared side of the account lock, like follow
    let _account = d.account.read().await;
    if b.generation.load(std::sync::atomic::Ordering::SeqCst) != gen0 {
        return Err(
            "the account changed while this command waited; nothing was done, try again".into(),
        );
    }
    let t = b.acquire().await?;
    let r = async {
        b.goto(&t, PAGE).await?;
        let who = serde_json::to_string(&spec).unwrap_or_else(|_| "\"\"".into());
        if a.flag("dry") {
            let v = eval_obj(
                &b,
                &t,
                format!("window.__fb.birthdayPeek({who}).then(JSON.stringify)"),
            )
            .await?;
            let name = v["name"].as_str().unwrap_or("");
            if !v["wish"].as_bool().unwrap_or(false) {
                return Err(format!(
                    "no birthday composer for {name}: only rows with a wish box can be answered from this page"
                ));
            }
            let when = v["when"].as_str().unwrap_or("");
            out.line(format!("dry: would wish\t{name}\t{when}"));
            return Ok(());
        }
        let v = eval_obj(
            &b,
            &t,
            format!("window.__fb.birthdayFocus({who}).then(JSON.stringify)"),
        )
        .await?;
        let name = v["name"].as_str().unwrap_or("").to_string();
        type_text(&b, &t, &message).await?;
        // the draft must be the requested text before anything is sent
        let v = eval_obj(
            &b,
            &t,
            format!("window.__fb.birthdayDraft({who}).then(JSON.stringify)"),
        )
        .await?;
        let draft = v["text"].as_str().unwrap_or("");
        if norm(draft) != norm(&message) {
            return Err(if draft.is_empty() {
                "the wish text did not land in the box; nothing was posted".into()
            } else {
                "the wish box holds different text than requested; nothing was posted".into()
            });
        }
        if out.cancelled() {
            return Err("cancelled by client; nothing was posted".into());
        }
        let sent_js = format!(
            "window.__fb.birthdaySent({who},{}).then(JSON.stringify)",
            serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".into())
        );
        let sent = |v: &Value| v.as_bool() == Some(true) || v.as_str() == Some("true");
        // the wish box posts on Enter, like a comment box
        b.key(&t, "Enter", "Enter", 13, 0).await?;
        let mut ok = false;
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if sent(&b.eval(&t, &sent_js).await?) {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        if !ok {
            // some layouts grow a Post button once the box has text
            let clicked = b
                .eval(
                    &t,
                    &format!("window.__fb.birthdayPostBtn({who}).then(JSON.stringify)"),
                )
                .await?;
            if clicked.as_bool() == Some(true) || clicked.as_str() == Some("true") {
                let deadline = Instant::now() + Duration::from_secs(10);
                while Instant::now() < deadline {
                    if sent(&b.eval(&t, &sent_js).await?) {
                        ok = true;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(150)).await;
                }
            }
        }
        if !ok {
            return Err(format!("the birthday wish did not register for {name}"));
        }
        out.line(format!("wished\t{name}"));
        Ok(())
    }
    .await;
    b.release(t).await;
    r
}
