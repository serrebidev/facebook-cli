use crate::cdp::{Cdp, Res};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

pub const INJECT: &str = concat!(
    include_str!("../js/lib.js"),
    ";\n",
    include_str!("../js/msg.js"),
    ";\n",
    include_str!("../js/feed.js"),
    ";\n",
    include_str!("../js/ops.js"),
    ";\n",
    include_str!("../js/act.js"),
    ";\n",
    include_str!("../js/page.js")
);

pub struct Tab {
    pub target: String,
    hidden: bool,
    pub session: String,
    home: std::sync::Weak<Browser>,
    armed: bool,
    /// browser generation when handed out (see `Browser::generation`)
    gen_at: u64,
    /// what the tab last showed (e.g. "messages"); lets ops reuse a warm page
    pub kind: String,
    /// this page uses Messenger, so the parked pages stay awake (see `Parked`)
    messenger: std::sync::atomic::AtomicBool,
    /// a page with live work (a Messenger restore still verifying): no other command may take
    /// it and navigate it away before this time
    live_until: Option<std::time::Instant>,
    permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

/// How long a still-restoring Messenger page stays out of reach of other commands.
const LIVE_HOLD: std::time::Duration = std::time::Duration::from_secs(600);

/// A tab that is dropped while an op still holds it (cancel/timeout/panic) may be mid-script: close it.
impl Drop for Tab {
    fn drop(&mut self) {
        if self.armed
            && let Some(b) = self.home.upgrade()
        {
            let target = std::mem::take(&mut self.target);
            let session = std::mem::take(&mut self.session);
            let messenger = self.messenger.load(std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(async move {
                b.forget(&session, messenger).await;
                b.owned.lock().await.remove(&target);
                let _ = b
                    .cdp
                    .call(None, "Target.closeTarget", json!({"targetId":target}))
                    .await;
            });
        }
    }
}

pub static UA: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub struct Browser {
    pub cdp: Arc<Cdp>,
    slots: Arc<tokio::sync::Semaphore>,
    /// set once this browser is known to hold a Facebook login
    pub session_ok: std::sync::atomic::AtomicBool,
    /// a page showed the login form: the imported session was revoked or expired
    pub stale_session: std::sync::atomic::AtomicBool,
    /// bumped when the logged-in account changes: tabs checked out before must not go back to the pool
    pub generation: std::sync::atomic::AtomicU64,
    /// this browser was launched with a visible window (`login --visible`)
    pub visible: std::sync::atomic::AtomicBool,
    idle: Mutex<Vec<Tab>>,
    owned: Mutex<HashSet<String>>,
    parked: Mutex<Parked>,
}

/// Messenger's worker is shared by every Facebook page of the browser. While another page that
/// takes part in it is frozen it can wait for that page forever, and the inbox stays an empty
/// shell: "no chat list" until a restart (live 2026-12-30). So parked pages sleep only while no
/// page uses Messenger, and pages that something else put to sleep are woken for it too.
#[derive(Default)]
struct Parked {
    /// sessions of the pages that should sleep
    sessions: HashSet<String>,
    /// how many pages use Messenger now
    messenger: usize,
}

const MAX_IDLE: usize = 6;

impl Browser {
    pub async fn init(cdp: Arc<Cdp>, _requested_visible: bool) -> Arc<Browser> {
        // What we attached to may be an older process (daemon restarted, relay dropped): its real
        // mode decides, not what was asked for. Headless Chrome announces itself in its user agent.
        let mut visible = false;
        if let Ok(v) = cdp.call(None, "Browser.getVersion", json!({})).await
            && let Some(ua) = v["userAgent"].as_str()
        {
            visible = !ua.contains("HeadlessChrome");
            let _ = UA.set(ua.replace("HeadlessChrome", "Chrome"));
        }
        // not for the visible login browser: its Facebook tab is the one the user is typing into
        if !visible
            && crate::connect::managed()
            && let Ok(r) = cdp.call(None, "Target.getTargets", json!({})).await
        {
            // a previous connection (daemon crash, dead relay) may have left tabs behind: they are all ours
            for t in r["targetInfos"].as_array().into_iter().flatten() {
                if is_facebook_page(t) {
                    let id = t["targetId"].as_str().unwrap_or("");
                    let _ = cdp
                        .call(None, "Target.closeTarget", json!({"targetId": id}))
                        .await;
                }
            }
        }
        let b = Self::new(cdp);
        b.visible
            .store(visible, std::sync::atomic::Ordering::SeqCst);
        b
    }

    pub fn new(cdp: Arc<Cdp>) -> Arc<Browser> {
        let tabs = std::env::var("FB_TABS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        // "Leave site?" / alert dialogs would freeze a tab (e.g. navigating away from a filled composer)
        let (c, mut ev) = (Arc::downgrade(&cdp), cdp.subscribe());
        tokio::spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                let e = match ev.recv().await {
                    Ok(e) => e,
                    // a burst of events overran the queue: later dialogs still need an answer
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                };
                if e.method == "Page.javascriptDialogOpening" {
                    // weak: this task must not keep a dead connection alive
                    let Some(c) = c.upgrade() else { break };
                    let _ = c
                        .call(
                            e.session.as_deref(),
                            "Page.handleJavaScriptDialog",
                            json!({"accept":true}),
                        )
                        .await;
                }
            }
        });
        Arc::new(Browser {
            cdp,
            slots: Arc::new(tokio::sync::Semaphore::new(tabs)),
            session_ok: Default::default(),
            stale_session: Default::default(),
            generation: Default::default(),
            visible: Default::default(),
            idle: Mutex::new(Vec::new()),
            owned: Mutex::new(HashSet::new()),
            parked: Mutex::default(),
        })
    }

    pub async fn acquire(self: &Arc<Self>) -> Res<Tab> {
        self.acquire_kind("").await
    }

    /// Like `acquire`, but prefers an idle tab last released as `kind`.
    pub async fn acquire_kind(self: &Arc<Self>, kind: &str) -> Res<Tab> {
        let hidden = cfg!(windows)
            && windowless_inbox(kind, self.visible.load(std::sync::atomic::Ordering::SeqCst));
        let permit = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| e.to_string())?;
        loop {
            let popped = {
                let mut idle = self.idle.lock().await;
                // a page holding live work is never reused until its hold ends
                let free = |t: &Tab| {
                    t.hidden == hidden
                        && t.live_until.is_none_or(|u| std::time::Instant::now() >= u)
                };
                match idle.iter().rposition(|t| t.kind == kind && free(t)) {
                    Some(i) => Some(idle.remove(i)),
                    None => idle.iter().rposition(free).map(|i| idle.remove(i)),
                }
            };
            let Some(mut t) = popped else {
                break;
            };
            // armed while probing: if this future is cancelled, the tab is closed instead of leaked
            t.armed = true;
            // pooled tabs are frozen (see release_as): wake this one before
            // probing, or the probe itself would stall on a frozen page
            self.set_lifecycle(&t, false).await;
            let alive = self
                .cdp
                .call(
                    Some(&t.session),
                    "Runtime.evaluate",
                    json!({"expression":"1"}),
                )
                .await
                .is_ok();
            // a tab pooled before an account change shows the old account: drop it, never restamp it
            let current = t.gen_at == self.generation.load(std::sync::atomic::Ordering::SeqCst);
            if alive && current {
                t.permit = Some(permit);
                // a warm inbox is used as it is, without `goto`
                if t.kind.starts_with("messages") {
                    self.use_messenger(&t, true).await;
                }
                return Ok(t);
            }
            // dead page (renderer crash): close its target so it is not orphaned
            self.close(t).await;
        }
        self.new_target(Some(permit), hidden).await
    }

    /// A fresh tab (optionally holding a `FB_TABS` slot). Creation runs in its own task, which also
    /// owns the slot: if the caller is cancelled the task still finishes, and the guard inside it
    /// closes the target and frees the slot.
    pub async fn new_tab(
        self: &Arc<Self>,
        permit: Option<tokio::sync::OwnedSemaphorePermit>,
    ) -> Res<Tab> {
        self.new_target(permit, false).await
    }

    async fn new_target(
        self: &Arc<Self>,
        permit: Option<tokio::sync::OwnedSemaphorePermit>,
        hidden: bool,
    ) -> Res<Tab> {
        let me = self.clone();
        tokio::spawn(async move {
            // no inner timeout: cancelling here could drop the createTarget reply and orphan the tab
            let mut tab = me.create_tab(hidden).await?;
            tab.permit = permit;
            Ok(tab)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn create_tab(self: &Arc<Self>, hidden: bool) -> Res<Tab> {
        let r = self
            .cdp
            .call(None, "Target.createTarget", target_options(hidden))
            .await?;
        let target = r["targetId"].as_str().ok_or("no targetId")?.to_string();
        self.owned.lock().await.insert(target.clone());
        // the guard exists before the next await, so cancellation closes the target
        let mut tab = Tab {
            target,
            hidden,
            session: String::new(),
            home: Arc::downgrade(self),
            armed: true,
            gen_at: self.generation.load(std::sync::atomic::Ordering::SeqCst),
            kind: String::new(),
            messenger: Default::default(),
            live_until: None,
            permit: None,
        };
        // bounded once the guard exists: a stalled setup closes the target and frees the slot
        let setup = async {
            let r = self
                .cdp
                .call(
                    None,
                    "Target.attachToTarget",
                    json!({"targetId":tab.target,"flatten":true}),
                )
                .await?;
            tab.session = r["sessionId"].as_str().ok_or("no sessionId")?.to_string();
            let s = Some(tab.session.as_str());
            if hidden {
                // A windowless target starts at 0 by 0, so virtualized lists would render no rows.
                self.cdp
                    .call(
                        s,
                        "Emulation.setDeviceMetricsOverride",
                        json!({"width":1366,"height":900,"deviceScaleFactor":1,"mobile":false}),
                    )
                    .await?;
            }
            let _ = tokio::join!(
                self.cdp.call(s, "Page.enable", json!({})),
                self.cdp.call(
                    s,
                    "Emulation.setFocusEmulationEnabled",
                    json!({"enabled":true})
                ),
                self.cdp.call(
                    s,
                    "Page.addScriptToEvaluateOnNewDocument",
                    json!({"source":INJECT})
                ),
                self.cdp.call(
                    s,
                    "Emulation.setUserAgentOverride",
                    json!({"userAgent":UA.get().cloned().unwrap_or_default()})
                ),
            );
            Ok::<(), String>(())
        };
        tokio::time::timeout(std::time::Duration::from_secs(30), setup)
            .await
            .map_err(|_| "setting up a tab timed out".to_string())??;
        Ok(tab)
    }

    /// Close every pooled tab (their pages belong to a previous login).
    pub async fn close_idle(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let tabs: Vec<Tab> = std::mem::take(&mut *self.idle.lock().await);
        for t in tabs {
            self.close(t).await;
        }
    }

    pub async fn idle_count(&self) -> usize {
        self.idle.lock().await.len()
    }

    pub async fn release(&self, t: Tab) {
        self.release_as(t, "").await
    }

    /// Pool a tab WITHOUT freezing it: the page still has live work (a
    /// Messenger restore verifying in the page) that a frozen page cannot
    /// finish. Costs CPU while parked; use only when freezing would kill
    /// in-flight work the user is waiting on.
    pub async fn release_live(&self, t: Tab) {
        self.release_as_frozen(t, "", false).await
    }

    pub async fn release_as(&self, t: Tab, kind: &str) {
        self.release_as_frozen(t, kind, true).await
    }

    async fn release_as_frozen(&self, mut t: Tab, kind: &str, freeze: bool) {
        // armed until it is pooled: a command cancelled in here must not leak the page or its count
        t.permit = None;
        // the account changed while this tab was in use: its page belongs to the previous login
        if t.gen_at != self.generation.load(std::sync::atomic::Ordering::SeqCst) {
            self.close(t).await;
            return;
        }
        t.kind = kind.to_string();
        t.live_until = (!freeze).then(|| std::time::Instant::now() + LIVE_HOLD);
        let idle = self.idle.lock().await;
        if idle.len() < MAX_IDLE {
            // Freeze the parked page: Facebook tabs run heavy timers, and
            // the browser is launched with background throttling disabled,
            // so an unfrozen pooled tab burns CPU the whole time it waits.
            // acquire_kind unfreezes before use; a frozen tab that Chrome
            // discards meanwhile is caught by the probe there.
            drop(idle);
            // A live Messenger page still needs the others awake.
            if freeze {
                self.set_lifecycle(&t, true).await;
                self.use_messenger(&t, false).await;
            }
            let mut idle = self.idle.lock().await;
            if idle.len() < MAX_IDLE {
                t.armed = false;
                idle.push(t);
                return;
            }
            drop(idle);
            self.close(t).await;
            return;
        }
        drop(idle);
        self.close(t).await;
    }

    pub async fn close(&self, mut t: Tab) {
        // cancelled in here, `Drop` does what is left
        t.armed = true;
        t.permit = None;
        self.parked.lock().await.sessions.remove(&t.session);
        self.use_messenger(&t, false).await;
        self.owned.lock().await.remove(&t.target);
        let _ = self
            .cdp
            .call(None, "Target.closeTarget", json!({"targetId":t.target}))
            .await;
        t.armed = false;
    }

    pub async fn close_all(&self) {
        let ids: Vec<String> = self.owned.lock().await.drain().collect();
        for id in ids {
            let _ = self
                .cdp
                .call(None, "Target.closeTarget", json!({"targetId":id}))
                .await;
        }
    }

    pub async fn goto(&self, t: &Tab, url: &str) -> Res<()> {
        self.use_messenger(t, is_messenger(url)).await;
        let mut rx = self.cdp.subscribe();
        let r = self
            .cdp
            .call(Some(&t.session), "Page.navigate", json!({"url":url}))
            .await?;
        if let Some(e) = r.get("errorText").and_then(Value::as_str) {
            return Err(format!("navigate: {e}"));
        }
        // a fragment-only change stays in the same document: no load event will ever come
        if r.get("loaderId").is_none() {
            return self.check_logged_in(t).await;
        }
        let deadline = tokio::time::sleep(Duration::from_secs(30));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    Ok(ev) if ev.session.as_deref() == Some(&t.session) && ev.method == "Page.domContentEventFired" => return self.check_logged_in(t).await,
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return Err("chrome connection closed".into()),
                },
                _ = &mut deadline => return self.check_logged_in(t).await,
            }
        }
    }

    /// After loading a Facebook page: the login form means the session is gone.
    async fn check_logged_in(&self, t: &Tab) -> Res<()> {
        let out = self
            .eval(t, "(location.hostname==='facebook.com'||location.hostname.endsWith('.facebook.com'))&&(!!document.querySelector('input[name=pass]')||/^\\/(?:login(?:\\.php)?|checkpoint)(?:\\/|$)/.test(location.pathname))")
            .await
            .unwrap_or(Value::Bool(false));
        if out == Value::Bool(true) {
            self.session_ok
                .store(false, std::sync::atomic::Ordering::SeqCst);
            self.stale_session
                .store(true, std::sync::atomic::Ordering::SeqCst);
            return Err(crate::session::NOT_LOGGED_IN.into());
        }
        Ok(())
    }

    pub async fn eval(&self, t: &Tab, expr: &str) -> Res<Value> {
        let r = self
            .cdp
            .call(
                Some(&t.session),
                "Runtime.evaluate",
                json!({"expression":expr,"awaitPromise":true,"returnByValue":true}),
            )
            .await?;
        if let Some(ex) = r.get("exceptionDetails") {
            let msg = ex["exception"]["description"]
                .as_str()
                .or(ex["text"].as_str())
                .unwrap_or("js exception");
            return Err(format!("js: {msg}"));
        }
        Ok(r["result"].get("value").cloned().unwrap_or(Value::Null))
    }

    pub async fn insert_text(&self, t: &Tab, text: &str) -> Res<()> {
        self.cdp
            .call(Some(&t.session), "Input.insertText", json!({"text":text}))
            .await
            .map(|_| ())
    }

    /// Freeze or unfreeze a tab's page: a frozen page runs no timers and
    /// renders nothing, so a parked background tab costs no CPU. Best
    /// effort — a browser that refuses leaves the page exactly as it was.
    ///
    /// Focus emulation keeps a page visible, and Chrome does not freeze a visible page: it
    /// accepts the request and goes on drawing 60 frames a second. So the emulated focus goes
    /// first, and comes back last.
    ///
    /// Windowless pages are left alone: they draw nothing anyway, and one put to sleep takes
    /// idle time away from the other Facebook pages, whose timers then run 5 s late.
    pub async fn set_lifecycle(&self, t: &Tab, frozen: bool) {
        if t.hidden {
            return;
        }
        let mut parked = self.parked.lock().await;
        if frozen {
            parked.sessions.insert(t.session.clone());
            if parked.messenger > 0 {
                return;
            }
        } else {
            parked.sessions.remove(&t.session);
        }
        self.lifecycle(&t.session, frozen).await;
    }

    async fn lifecycle(&self, session: &str, frozen: bool) {
        for (method, params) in lifecycle_calls(frozen) {
            // a crashed page may never answer, and must not hold up the others
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                self.cdp.call(Some(session), method, params),
            )
            .await;
        }
    }

    /// Note whether `t` uses Messenger: a page that starts to wakes the parked pages, and
    /// they go back to sleep after the last one.
    async fn use_messenger(&self, t: &Tab, on: bool) {
        if t.messenger.load(std::sync::atomic::Ordering::SeqCst) == on {
            return;
        }
        // flag and count change together, under the lock: a command can be cancelled while it waits
        let mut parked = self.parked.lock().await;
        if t.messenger.swap(on, std::sync::atomic::Ordering::SeqCst) != on {
            self.count_messenger(&mut parked, on).await;
        }
    }

    async fn count_messenger(&self, parked: &mut Parked, on: bool) {
        parked.messenger = if on { parked.messenger + 1 } else { parked.messenger.saturating_sub(1) };
        // every new Messenger page wakes them again: the one before may have been cancelled halfway
        if on || parked.messenger == 0 {
            if on {
                self.wake_strangers().await;
            }
            for session in &parked.sessions {
                self.lifecycle(session, !on).await;
            }
        }
    }

    /// Wake the Facebook pages that are not this backend's: one left by an earlier backend, or a
    /// tab Chrome put to sleep. In the user's own browser they cannot be told apart, so none is
    /// closed.
    async fn wake_strangers(&self) {
        let targets = tokio::time::timeout(
            Duration::from_secs(2),
            self.cdp.call(None, "Target.getTargets", json!({})),
        )
        .await;
        let Ok(Ok(r)) = targets else { return };
        let owned = self.owned.lock().await.clone();
        for t in r["targetInfos"].as_array().into_iter().flatten() {
            let id = t["targetId"].as_str().unwrap_or("");
            if !is_facebook_page(t) || owned.contains(id) {
                continue;
            }
            let attach = json!({"targetId": id, "flatten": true});
            let attached = tokio::time::timeout(
                Duration::from_secs(2),
                self.cdp.call(None, "Target.attachToTarget", attach),
            )
            .await;
            let Ok(Ok(a)) = attached else { continue };
            let session = a["sessionId"].as_str().unwrap_or("");
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                self.cdp
                    .call(Some(session), "Page.setWebLifecycleState", json!({"state": "active"})),
            )
            .await;
            let detach = json!({"sessionId": session});
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                self.cdp.call(None, "Target.detachFromTarget", detach),
            )
            .await;
        }
    }

    /// A page is closing: it neither sleeps nor uses Messenger any more.
    async fn forget(&self, session: &str, messenger: bool) {
        let mut parked = self.parked.lock().await;
        parked.sessions.remove(session);
        if messenger {
            self.count_messenger(&mut parked, false).await;
        }
    }

    pub async fn key(&self, t: &Tab, key: &str, code: &str, vk: u32, modifiers: u32) -> Res<()> {
        let key = if modifiers & 8 != 0 && key.len() == 1 {
            const LOWER: &str = "abcdefghijklmnopqrstuvwxyz1234567890-=[]\\;',./`";
            const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ!@#$%^&*()_+{}|:\"<>?~";
            LOWER.find(key).map(|i| &UPPER[i..i + 1]).unwrap_or(key)
        } else {
            key
        };
        let text = (modifiers & 7 == 0 && (key.len() == 1 || key == "Enter"))
            .then_some(if key == "Enter" { "\r" } else { key });
        let mac = UA.get().is_some_and(|ua| ua.contains("Macintosh"));
        let commands = crate::keys::commands(mac, code, modifiers)?;
        for ty in [
            if text.is_some() {
                "keyDown"
            } else {
                "rawKeyDown"
            },
            "keyUp",
        ] {
            let mut params = json!({"type":ty,"key":key,"code":code,"windowsVirtualKeyCode":vk,"nativeVirtualKeyCode":vk,"modifiers":modifiers});
            if ty == "keyDown" {
                params["text"] = json!(text);
            }
            if ty != "keyUp" && !commands.is_empty() {
                params["commands"] = json!(commands);
            }
            self.cdp
                .call(Some(&t.session), "Input.dispatchKeyEvent", params)
                .await?;
        }
        Ok(())
    }
}

impl Browser {
    pub async fn mouse(
        &self,
        t: &Tab,
        ty: &str,
        x: f64,
        y: f64,
        button: &str,
        clicks: u32,
    ) -> Res<()> {
        self.cdp
            .call(
                Some(&t.session),
                "Input.dispatchMouseEvent",
                json!({"type":ty,"x":x,"y":y,"button":button,"buttons":if ty == "mousePressed" { 1 } else { 0 },"clickCount":clicks,"pointerType":"mouse"}),
            )
            .await
            .map(|_| ())
    }

    pub async fn hover(&self, t: &Tab, x: f64, y: f64) -> Res<()> {
        self.mouse(t, "mouseMoved", x, y, "none", 0).await
    }

    pub async fn click(&self, t: &Tab, x: f64, y: f64) -> Res<()> {
        self.mouse(t, "mouseMoved", x, y, "none", 0).await?;
        self.mouse(t, "mousePressed", x, y, "left", 1).await?;
        self.mouse(t, "mouseReleased", x, y, "left", 1).await
    }
}

/// A `Target.getTargets` entry that is a tab showing Facebook or Messenger.
fn is_facebook_page(t: &Value) -> bool {
    let url = t["url"].as_str().unwrap_or("");
    t["type"] == "page" && (url.contains("facebook.com") || url.contains("messenger.com"))
}

/// Any of Messenger's pages: the inbox or one conversation.
fn is_messenger(url: &str) -> bool {
    url.split("facebook.com/")
        .nth(1)
        .is_some_and(|path| path.split(['/', '?', '#']).next() == Some("messages"))
}

#[tokio::test]
async fn a_cancelled_command_leaves_the_messenger_count_right() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    // a Chrome that answers every command with nothing
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(Message::Text(text))) = ws.next().await {
            let v: Value = serde_json::from_str(text.as_str()).unwrap();
            let reply = json!({"id": v["id"], "result": {}}).to_string();
            let _ = ws.send(Message::text(reply)).await;
        }
    });
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let b = Browser::new(Cdp::connect(tcp, &format!("ws://{addr}/")).await.unwrap());
    let tab = |name: &str| Tab {
        target: name.into(),
        hidden: false,
        session: name.into(),
        home: Arc::downgrade(&b),
        armed: true,
        gen_at: 0,
        kind: String::new(),
        messenger: Default::default(),
        live_until: None,
        permit: None,
    };
    let short = Duration::from_millis(50);
    let (first, second) = (tab("first"), tab("second"));
    b.use_messenger(&first, true).await;

    let busy = b.parked.lock().await;
    assert!(tokio::time::timeout(short, b.use_messenger(&second, true)).await.is_err());
    drop(busy);
    drop(second);
    tokio::time::sleep(short * 4).await;
    assert_eq!(b.parked.lock().await.messenger, 1, "a use never counted is not subtracted");

    let busy = b.parked.lock().await;
    assert!(tokio::time::timeout(short, b.close(first)).await.is_err());
    drop(busy);
    tokio::time::sleep(short * 4).await;
    assert_eq!(b.parked.lock().await.messenger, 0, "a cancelled close still ends the use");
}

#[test]
fn messenger_pages_are_told_from_other_pages() {
    assert!(is_messenger("https://www.facebook.com/messages/t/"));
    assert!(is_messenger("https://www.facebook.com/messages/e2ee/t/9/"));
    assert!(is_messenger("https://www.facebook.com/messages"));
    assert!(!is_messenger("https://www.facebook.com/a/posts/1?next=/messages/"));
    assert!(!is_messenger("about:blank"));
}

fn lifecycle_calls(frozen: bool) -> [(&'static str, Value); 2] {
    let focus = ("Emulation.setFocusEmulationEnabled", json!({"enabled": !frozen}));
    let state = |state: &str| ("Page.setWebLifecycleState", json!({"state": state}));
    if frozen { [focus, state("frozen")] } else { [state("active"), focus] }
}

#[test]
fn a_page_loses_its_emulated_focus_before_it_is_frozen() {
    let [first, last] = lifecycle_calls(true);
    assert_eq!(first, ("Emulation.setFocusEmulationEnabled", json!({"enabled": false})));
    assert_eq!(last, ("Page.setWebLifecycleState", json!({"state": "frozen"})));
    let [first, last] = lifecycle_calls(false);
    assert_eq!(first, ("Page.setWebLifecycleState", json!({"state": "active"})));
    assert_eq!(last, ("Emulation.setFocusEmulationEnabled", json!({"enabled": true})));
}

// Windowless targets delay trusted mouse events used to reveal post links. Never pool
// them with interactive pages, even after a failed scan clears the tab kind.
fn windowless_inbox(kind: &str, visible: bool) -> bool {
    kind == "messages-list" && !visible
}

// Keep Windows screen readers on the user's window. Visible login still needs a real window.
fn target_options(hidden: bool) -> Value {
    if hidden {
        json!({"url":"about:blank","hidden":true,"background":true})
    } else {
        json!({"url":"about:blank","newWindow":true})
    }
}

#[test]
fn hidden_pages_cannot_open_a_window_but_login_can() {
    assert!(windowless_inbox("messages-list", false));
    assert!(!windowless_inbox("messages-list", true));
    for kind in ["", "messages", "posts", "feed"] {
        assert!(!windowless_inbox(kind, false));
    }
    let page = target_options(true);
    assert_eq!(page["hidden"], true);
    assert_eq!(page["background"], true);
    assert!(page.get("newWindow").is_none());
    assert_eq!(
        target_options(false),
        json!({"url":"about:blank","newWindow":true})
    );
}

#[tokio::test]
async fn dialogs_are_answered_after_the_event_queue_overran() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let (client, server) = tokio::io::duplex(1 << 20);
    let chrome = tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(server).await.unwrap();
        let event = |method: &str| Message::text(json!({"method": method, "params": {}}).to_string());
        ws.send(event("Page.javascriptDialogOpening")).await.unwrap();
        let first = ws.next().await.unwrap().unwrap();
        let id = serde_json::from_str::<Value>(first.to_text().unwrap()).unwrap()["id"].clone();
        // The task waits for this answer while more events arrive than its queue holds.
        for _ in 0..5000 {
            ws.send(event("Network.dataReceived")).await.unwrap();
        }
        ws.send(event("Page.javascriptDialogOpening")).await.unwrap();
        ws.send(Message::text(json!({"id": id, "result": {}}).to_string())).await.unwrap();
        let second = ws.next().await.unwrap().unwrap();
        assert!(second.to_text().unwrap().contains("Page.handleJavaScriptDialog"));
    });
    let _browser = Browser::new(Cdp::connect(client, "ws://localhost/").await.unwrap());
    tokio::time::timeout(Duration::from_secs(20), chrome)
        .await
        .expect("the second dialog was never answered")
        .unwrap();
}
