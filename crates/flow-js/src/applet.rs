//! `<AppletHost>`: a project-local view in its own QuickJS isolate.
//!
//! The engine installs a [`Loader`] that turns a `.tsx` path into bundled
//! source, or a `.fpkg` into the signed package's source. The isolate's
//! [`Access`] is the intersection of the `capabilities` prop, the host's
//! own grant, and the package declaration. Host tokens are copied in on
//! each change, and `host.post` / `host.on` cross a small bridge back to
//! the embedding view.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::{CStr, CString, c_int},
    path::Path,
    ptr,
    rc::Rc,
};

use flow_kernel::{
    Op,
    access::{Access, Capabilities},
    element::ThemeTokens,
    host_channel::HostBridge,
};
use rquickjs::qjs;

use crate::{
    dom, env,
    host::{Host, HostOptions, Shared},
    modules::{Export, Ts},
    reactive::{self, arg},
};

type JsValue = qjs::JSValue;
type JsContext = qjs::JSContext;

/// Bundled applet source plus the capabilities its package declared.
pub struct Program {
    /// Bundled ES module source.
    pub code: String,
    /// Capabilities the package declared. `None` for a loose `.tsx` view.
    pub declared: Option<Capabilities>,
}

/// Turns `src` into a [`Program`]. The engine's loader bundles `.tsx` and
/// opens `.fpkg`.
pub type Loader = Rc<dyn Fn(&Path) -> Result<Program, String>>;

/// Open isolates, keyed by the id handed back to the component.
#[derive(Default)]
pub(crate) struct Table {
    next: u32,
    sessions: HashMap<u32, Session>,
}

struct Session {
    host: Host,
    on_message: Cell<JsValue>,
    on_text: Cell<JsValue>,
    inbox: Rc<RefCell<Vec<flow_kernel::JsonValue>>>,
    text: RefCell<String>,
    /// The text already handed to `on_text`, so a later poll does not set it again.
    delivered: RefCell<String>,
}

struct Inbox {
    inbox: Rc<RefCell<Vec<flow_kernel::JsonValue>>>,
}

impl HostBridge for Inbox {
    fn params(&self) -> flow_kernel::JsonValue {
        serde_json::json!({})
    }

    fn call(&self, _id: u64, name: &str, _data: flow_kernel::JsonValue) -> Result<(), String> {
        Err(format!("an applet cannot call the host ({name})"))
    }

    fn post(&self, name: &str, data: flow_kernel::JsonValue) {
        self.inbox
            .borrow_mut()
            .push(serde_json::json!({ "name": name, "data": data }));
    }
}

/// The isolate's access: `requested` narrowed to the host's effective
/// grant, then narrowed again by the package declaration when it has one.
pub(crate) fn applet_access(
    host: &Access,
    requested: &Capabilities,
    package_declared: Option<&Capabilities>,
) -> Access {
    let ceiling = match &host.granted {
        Some(granted) => host.declared.narrowed_to(granted),
        None => host.declared.clone(),
    };
    let asked = requested.narrowed_to(&ceiling);
    let declared = package_declared
        .map(|declared| declared.narrowed_to(&asked))
        .unwrap_or_else(|| asked.clone());
    Access {
        declared,
        granted: Some(asked),
    }
}

/// `<AppletHost>` of `@intacht/flow`.
pub(crate) const APPLET_HOST: crate::modules::Item = (
    "AppletHost",
    Export::Value(applet_host),
    Ts::function(
        "A project-local `.tsx` view or `.fpkg` applet in its own isolate.\n\
         `capabilities` is narrowed to the host's own grant. `onMessage` hears\n\
         posts from the applet's `host.post`. `bridge` receives `{ postMessage }`\n\
         once the applet is open.",
        &["(props: AppletHostProps): JSX.Element"],
    ),
);

fn applet_host(cx: *mut JsContext) -> JsValue {
    const SOURCE: &str = "(signal, effect, element, insert, open, post, close) => function AppletHost(props) {\n\
        const label = signal(\"\");\n\
        const slot = { id: 0 };\n\
        const bridge = { postMessage(message) { post(slot.id, message); } };\n\
        effect(() => {\n\
            const opened = open(props.src, props.capabilities, props.onMessage, (text) => label.set(text));\n\
            slot.id = opened.id;\n\
            label.set(opened.text || \"\");\n\
            const sink = props.bridge || props.ref;\n\
            if (typeof sink === \"function\") sink(bridge);\n\
            return () => close(slot.id);\n\
        });\n\
        const node = element(\"text\");\n\
        insert(node, () => label());\n\
        return node;\n\
    }\0";
    // SAFETY: a NUL-terminated script in this context.
    let factory = unsafe {
        qjs::JS_Eval(
            cx,
            SOURCE.as_ptr().cast(),
            (SOURCE.len() - 1) as _,
            c"<flow:applet>".as_ptr(),
            qjs::JS_EVAL_TYPE_GLOBAL as c_int,
        )
    };
    if unsafe { qjs::JS_IsException(factory) } {
        return factory;
    }
    let mut args = [
        native(cx, c"signal", reactive::signal, 2),
        native(cx, c"effect", reactive::effect, 1),
        native(cx, c"element", dom::element, 1),
        native(cx, c"insert", dom::insert, 3),
        native(cx, c"open", open, 4),
        native(cx, c"post", post, 2),
        native(cx, c"close", close, 1),
    ];
    // SAFETY: the factory and its arguments are live values of this context.
    let component = unsafe { qjs::JS_Call(cx, factory, qjs::JS_UNDEFINED, 7, args.as_mut_ptr()) };
    unsafe {
        qjs::JS_FreeValue(cx, factory);
        for arg in args {
            qjs::JS_FreeValue(cx, arg);
        }
    }
    component
}

fn native(cx: *mut JsContext, name: &CStr, func: reactive::Native, length: c_int) -> JsValue {
    reactive::new_function(cx, name, func, length)
}

unsafe extern "C" fn open(
    cx: *mut JsContext,
    _this: JsValue,
    argc: c_int,
    argv: *mut JsValue,
) -> JsValue {
    let src = arg(argc, argv, 0);
    let capabilities = arg(argc, argv, 1);
    let on_message = arg(argc, argv, 2);
    let on_text = arg(argc, argv, 3);
    let Some(src) = dom::string_arg(cx, src) else {
        return throw(cx, "AppletHost src must be a string");
    };
    let requested = match capabilities_of(cx, capabilities) {
        Ok(caps) => caps,
        Err(message) => return throw(cx, &message),
    };
    let shared = dom::shared(cx);
    let loader = shared.applet_loader.borrow().clone();
    let Some(loader) = loader else {
        return throw(cx, "AppletHost has no loader");
    };
    let program = match loader(Path::new(&src)) {
        Ok(program) => program,
        Err(message) => return throw(cx, &message),
    };
    let host_access = shared.system_access.borrow().clone();
    let access = applet_access(&host_access, &requested, program.declared.as_ref());
    let child = match Host::with_options(HostOptions {
        harden: true,
        ..HostOptions::default()
    }) {
        Ok(host) => host,
        Err(err) => return throw(cx, &err.message),
    };
    child.set_system_access(access, None);
    if let Some(environment) = env::current_environment(cx) {
        child.set_environment(&environment);
    }
    child.set_tokens(env::tokens_arc(cx));
    child.set_theme_tokens(env::theme_tokens(cx));
    let inbox = Rc::new(RefCell::new(Vec::new()));
    child.set_host_bridge(Rc::new(Inbox {
        inbox: inbox.clone(),
    }));
    if let Err(err) = child.eval_source(&program.code) {
        return throw(cx, &err.message);
    }
    let mut ops = Vec::new();
    child.run_jobs();
    ops.extend(child.take_ops().ops);
    let text = latest_text(&ops);
    let id = {
        let mut table = shared.applets.borrow_mut();
        let id = table.next;
        table.next = table.next.wrapping_add(1);
        // SAFETY: the callbacks are borrowed arguments; the session holds its own refs.
        let session = Session {
            host: child,
            on_message: Cell::new(unsafe { qjs::JS_DupValue(cx, on_message) }),
            on_text: Cell::new(unsafe { qjs::JS_DupValue(cx, on_text) }),
            inbox,
            text: RefCell::new(text.clone()),
            delivered: RefCell::new(String::new()),
        };
        table.sessions.insert(id, session);
        id
    };
    object(cx, id, &text)
}

unsafe extern "C" fn post(
    cx: *mut JsContext,
    _this: JsValue,
    argc: c_int,
    argv: *mut JsValue,
) -> JsValue {
    let id = match int_arg(cx, arg(argc, argv, 0)) {
        Some(id) => id,
        None => return throw(cx, "AppletHost post without an open applet"),
    };
    let data = match json_arg(cx, arg(argc, argv, 1)) {
        Ok(data) => data,
        Err(message) => return throw(cx, &message),
    };
    let shared = dom::shared(cx);
    let delivery = {
        let table = shared.applets.borrow();
        let Some(session) = table.sessions.get(&id) else {
            return throw(cx, "AppletHost post after close");
        };
        session.host.host_event("message", data);
        refresh(session);
        take_delivery(cx, session)
    };
    deliver(cx, delivery);
    qjs::JS_UNDEFINED
}

unsafe extern "C" fn close(
    cx: *mut JsContext,
    _this: JsValue,
    argc: c_int,
    argv: *mut JsValue,
) -> JsValue {
    let Some(id) = int_arg(cx, arg(argc, argv, 0)) else {
        return qjs::JS_UNDEFINED;
    };
    let shared = dom::shared(cx);
    if let Some(session) = shared.applets.borrow_mut().sessions.remove(&id) {
        free_session(cx, session);
    }
    qjs::JS_UNDEFINED
}

/// Pushes the host's current tokens into open applets and mirrors their text.
pub(crate) fn sync_children(cx: *mut JsContext) {
    let shared = dom::shared(cx);
    let tokens = env::tokens_arc(cx);
    let ids: Vec<u32> = shared.applets.borrow().sessions.keys().copied().collect();
    for id in ids {
        let table = shared.applets.borrow();
        if let Some(session) = table.sessions.get(&id) {
            session.host.set_tokens(tokens.clone());
            refresh(session);
        }
    }
    poll(&shared, cx);
}

/// Copies a new theme resolver into open applets.
pub(crate) fn sync_theme(cx: *mut JsContext, theme: ThemeTokens) {
    let shared = dom::shared(cx);
    let ids: Vec<u32> = shared.applets.borrow().sessions.keys().copied().collect();
    for id in ids {
        let table = shared.applets.borrow();
        if let Some(session) = table.sessions.get(&id) {
            session.host.set_theme_tokens(theme.clone());
        }
    }
}

/// Reads applet reactions into the parent view.
pub(crate) fn poll(shared: &Shared, cx: *mut JsContext) {
    let ids: Vec<u32> = shared.applets.borrow().sessions.keys().copied().collect();
    for id in ids {
        let delivery = {
            let table = shared.applets.borrow();
            let Some(session) = table.sessions.get(&id) else {
                continue;
            };
            refresh(session);
            take_delivery(cx, session)
        };
        deliver(cx, delivery);
    }
}

/// Drops open applets and frees the parent callbacks they hold.
pub(crate) fn clear(shared: &Shared, cx: *mut JsContext) {
    let sessions = std::mem::take(&mut shared.applets.borrow_mut().sessions);
    for (_, session) in sessions {
        free_session(cx, session);
    }
}

fn refresh(session: &Session) {
    session.host.run_jobs();
    let mut ops = Vec::new();
    ops.extend(session.host.take_ops().ops);
    let text = latest_text(&ops);
    if !text.is_empty() {
        *session.text.borrow_mut() = text;
    }
}

struct Delivery {
    text: Option<String>,
    messages: Vec<flow_kernel::JsonValue>,
    on_text: JsValue,
    on_message: JsValue,
}

fn take_delivery(cx: *mut JsContext, session: &Session) -> Delivery {
    let text = session.text.borrow().clone();
    let text = {
        let mut delivered = session.delivered.borrow_mut();
        if *delivered == text {
            None
        } else {
            delivered.clone_from(&text);
            Some(text).filter(|text| !text.is_empty())
        }
    };
    let messages = session.inbox.borrow_mut().drain(..).collect();
    // SAFETY: the session's callbacks stay owned; these are extra refs freed
    // after the call.
    Delivery {
        text,
        messages,
        on_text: unsafe { qjs::JS_DupValue(cx, session.on_text.get()) },
        on_message: unsafe { qjs::JS_DupValue(cx, session.on_message.get()) },
    }
}

fn deliver(cx: *mut JsContext, delivery: Delivery) {
    if let Some(text) = delivery.text {
        let arg = string(cx, &text);
        call1(cx, delivery.on_text, arg);
    }
    unsafe { qjs::JS_FreeValue(cx, delivery.on_text) };
    if delivery.messages.is_empty() {
        unsafe { qjs::JS_FreeValue(cx, delivery.on_message) };
        return;
    }
    for message in &delivery.messages {
        let arg = crate::host::json_to_js(cx, message);
        // json_to_js returns an owned value; call1 frees it.
        call1(cx, delivery.on_message, arg);
    }
    unsafe { qjs::JS_FreeValue(cx, delivery.on_message) };
}

fn free_session(cx: *mut JsContext, session: Session) {
    unsafe {
        let on_message = session.on_message.replace(qjs::JS_UNDEFINED);
        let on_text = session.on_text.replace(qjs::JS_UNDEFINED);
        if !qjs::JS_IsUndefined(on_message) {
            qjs::JS_FreeValue(cx, on_message);
        }
        if !qjs::JS_IsUndefined(on_text) {
            qjs::JS_FreeValue(cx, on_text);
        }
    }
    drop(session);
}

fn latest_text(ops: &[Op]) -> String {
    let mut text = String::new();
    for op in ops {
        if let Op::CreateText { text: next, .. } | Op::SetText { text: next, .. } = op {
            text.clone_from(next);
        }
    }
    text
}

fn capabilities_of(cx: *mut JsContext, value: JsValue) -> Result<Capabilities, String> {
    if unsafe { qjs::JS_IsUndefined(value) || qjs::JS_IsNull(value) } {
        return Ok(Capabilities::default());
    }
    let json = json_arg(cx, value)?;
    Capabilities::from_json(&json)
}

fn json_arg(cx: *mut JsContext, value: JsValue) -> Result<flow_kernel::JsonValue, String> {
    if unsafe { qjs::JS_IsUndefined(value) || qjs::JS_IsNull(value) } {
        return Ok(flow_kernel::JsonValue::Null);
    }
    // SAFETY: a dup the converter owns, from a live context.
    let owned = unsafe {
        let rcx = rquickjs::Ctx::from_raw(ptr::NonNull::new_unchecked(cx));
        rquickjs::Value::from_raw(rcx, qjs::JS_DupValue(cx, value))
    };
    crate::protocol::to_json(&owned).map_err(|err| err.to_string())
}

fn object(cx: *mut JsContext, id: u32, text: &str) -> JsValue {
    // SAFETY: a new object and its own properties.
    unsafe {
        let object = qjs::JS_NewObject(cx);
        qjs::JS_SetPropertyStr(
            cx,
            object,
            c"id".as_ptr(),
            qjs::JS_NewFloat64(f64::from(id)),
        );
        qjs::JS_SetPropertyStr(cx, object, c"text".as_ptr(), string(cx, text));
        object
    }
}

fn string(cx: *mut JsContext, text: &str) -> JsValue {
    // SAFETY: a new string copied from `text`.
    unsafe { qjs::JS_NewStringLen(cx, text.as_ptr().cast(), text.len() as _) }
}

fn int_arg(cx: *mut JsContext, value: JsValue) -> Option<u32> {
    let mut out = 0_i32;
    // SAFETY: a live value; a failed conversion leaves an exception.
    let rc = unsafe { qjs::JS_ToInt32(cx, &mut out, value) };
    if rc != 0 {
        unsafe { qjs::JS_FreeValue(cx, qjs::JS_GetException(cx)) };
        return None;
    }
    Some(out as u32)
}

fn call1(cx: *mut JsContext, func: JsValue, mut arg: JsValue) {
    if unsafe { qjs::JS_IsUndefined(func) || qjs::JS_IsNull(func) || !qjs::JS_IsFunction(cx, func) }
    {
        unsafe { qjs::JS_FreeValue(cx, arg) };
        return;
    }
    // SAFETY: `func` and `arg` are live; the call does not consume them.
    let result = unsafe { qjs::JS_Call(cx, func, qjs::JS_UNDEFINED, 1, &mut arg) };
    unsafe {
        qjs::JS_FreeValue(cx, arg);
        if qjs::JS_IsException(result) {
            qjs::JS_FreeValue(cx, qjs::JS_GetException(cx));
        } else {
            qjs::JS_FreeValue(cx, result);
        }
    }
}

fn throw(cx: *mut JsContext, message: &str) -> JsValue {
    let message = CString::new(message.replace('\0', " "))
        .unwrap_or_else(|_| CString::new("applet").expect("static"));
    // SAFETY: `message` lives for the call.
    unsafe { qjs::JS_ThrowTypeError(cx, c"%s".as_ptr(), message.as_ptr()) };
    qjs::JS_EXCEPTION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applet_access_stays_inside_the_host_grant() {
        let host = Access {
            declared: Capabilities::from_json(&serde_json::json!({
                "host": ["message"]
            }))
            .unwrap(),
            granted: None,
        };
        let requested = Capabilities::from_json(&serde_json::json!({
            "clipboard": true,
            "host": ["message", "admin"]
        }))
        .unwrap();
        let access = applet_access(&host, &requested, None);
        assert!(!access.allows_clipboard());
        assert!(access.allows_host("message"));
        assert!(!access.allows_host("admin"));
    }
}
