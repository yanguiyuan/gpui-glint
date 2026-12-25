//! Trusted-Types-safe JS runtime & IPC bridge injected into mounted WebViews.
//!
//! Uses only `document.createElement` and `textContent` (never `innerHTML`) so style
//! and DOM tweaks remain compatible with sites enforcing Trusted Types CSP (e.g. Gemini).
use crate::model::WebTweakSpec;
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcMessage {
    SendToAgent {
        title: Option<String>,
        content: String,
    },
    OpenExternal {
        url: String,
    },
    Toast {
        message: String,
        kind: Option<String>,
    },
    UrlChanged {
        url: String,
        title: Option<String>,
    },
}

/// Core host runtime injected at document initialization via `with_initialization_script`.
/// Automatically aborts on authentication and anti-bot challenge domains so login flows stay untouched.
pub const HOST_RUNTIME_JS: &str = r#"
(function() {
  try {
    if (window.top !== window.self) return;
  } catch (_) {
    return;
  }
  const SENSITIVE_HOSTS = [
    'accounts.google.com',
    'myaccount.google.com',
    'challenges.cloudflare.com',
    'auth.openai.com',
    'auth0.openai.com',
    'appleid.apple.com',
    'login.microsoftonline.com'
  ];
  try {
    const h = (location && location.hostname ? location.hostname : '').toLowerCase();
    if (SENSITIVE_HOSTS.some((d) => h === d || h.endsWith('.' + d))) return;
  } catch (_) {
    return;
  }
  if (window.__glint) return;
  const plugins = new Map();
  const themeListeners = new Set();
  const routeListeners = new Set();
  const mountWatchers = new Map();
  let currentTheme = 'light';
  let observer = null;

  function post(payload) {
    try {
      if (window.ipc && typeof window.ipc.postMessage === 'function') {
        window.ipc.postMessage(JSON.stringify(payload));
      }
    } catch (_) {}
  }

  function ensureObserver() {
    if (observer || !document.documentElement) return;
    observer = new MutationObserver(() => {
      for (const entry of mountWatchers.values()) {
        try {
          const nodes = document.querySelectorAll(entry.selector);
          for (const node of nodes) {
            if (!entry.seen.has(node)) {
              entry.seen.add(node);
              entry.cb(node);
            }
          }
        } catch (_) {}
      }
    });
    observer.observe(document.documentElement, { childList: true, subtree: true });
  }

  function watchRouteNonInvasive() {
    let lastHref = location.href;
    const notifyRoute = () => {
      if (location.href !== lastHref) {
        lastHref = location.href;
        post({ type: 'url_changed', url: lastHref, title: document.title || null });
        for (const cb of routeListeners) {
          try { cb(lastHref); } catch (_) {}
        }
      }
    };
    try {
      window.addEventListener('popstate', notifyRoute);
      window.addEventListener('hashchange', notifyRoute);
      if (window.navigation && typeof window.navigation.addEventListener === 'function') {
        window.navigation.addEventListener('navigatesuccess', notifyRoute);
      }
    } catch (_) {}
  }
  watchRouteNonInvasive();

  function applyStyle(id, css) {
    const run = () => {
      const host = document.head || document.documentElement;
      if (!host) return;
      let el = document.querySelector('style[data-glint-plugin="' + CSS.escape(id) + '"]');
      if (!css || !css.trim()) {
        if (el) el.remove();
        return;
      }
      if (!el) {
        el = document.createElement('style');
        el.setAttribute('data-glint-plugin', id);
        host.appendChild(el);
      }
      el.textContent = css;
    };
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', run, { once: true });
    } else {
      run();
    }
  }

  function removeStyle(id) {
    try {
      const el = document.querySelector('style[data-glint-plugin="' + CSS.escape(id) + '"]');
      if (el) el.remove();
    } catch (_) {}
  }

  function createScopedApi(pluginId, settings) {
    const watcherKeys = [];
    const localThemeListeners = [];
    const localRouteListeners = [];
    return {
      api: {
        get theme() { return currentTheme; },
        settings: Object.freeze(Object.assign({}, settings || {})),
        onThemeChange(cb) {
          themeListeners.add(cb);
          localThemeListeners.push(cb);
          return () => themeListeners.delete(cb);
        },
        onRouteChange(cb) {
          routeListeners.add(cb);
          localRouteListeners.push(cb);
          return () => routeListeners.delete(cb);
        },
        onMount(selector, cb) {
          const key = pluginId + '::' + selector + '::' + Math.random().toString(36).slice(2);
          const entry = { selector, cb, seen: new WeakSet() };
          mountWatchers.set(key, entry);
          watcherKeys.push(key);
          const scan = () => {
            ensureObserver();
            try {
              for (const node of document.querySelectorAll(selector)) {
                if (!entry.seen.has(node)) {
                  entry.seen.add(node);
                  cb(node);
                }
              }
            } catch (_) {}
          };
          if (document.readyState === 'loading') {
            document.addEventListener('DOMContentLoaded', scan, { once: true });
          } else {
            scan();
          }
          return () => mountWatchers.delete(key);
        },
        emit(action, payload) {
          if (action === 'send_to_agent' && payload && typeof payload.content === 'string') {
            post({ type: 'send_to_agent', title: payload.title || document.title || null, content: payload.content });
          } else if (action === 'toast' && payload && typeof payload.message === 'string') {
            post({ type: 'toast', message: payload.message, kind: payload.kind || 'info' });
          } else if (action === 'open_external' && payload && typeof payload.url === 'string') {
            post({ type: 'open_external', url: payload.url });
          }
        },
        register(handlers) {
          const rec = plugins.get(pluginId);
          if (rec) rec.handlers = handlers || {};
        }
      },
      cleanup() {
        for (const k of watcherKeys) mountWatchers.delete(k);
        for (const cb of localThemeListeners) themeListeners.delete(cb);
        for (const cb of localRouteListeners) routeListeners.delete(cb);
      }
    };
  }

  window.__glint = {
    _applyStyle: applyStyle,
    _removeStyle: removeStyle,
    _setTheme(theme) {
      currentTheme = theme === 'dark' ? 'dark' : 'light';
      try {
        if (document.documentElement) {
          document.documentElement.dataset.glintTheme = currentTheme;
        }
      } catch (_) {}
      for (const cb of themeListeners) {
        try { cb(currentTheme); } catch (_) {}
      }
    },
    _mountPluginFn(id, factory, settings) {
      window.__glint._unmountPlugin(id);
      const scoped = createScopedApi(id, settings);
      const rec = { handlers: {}, cleanup: scoped.cleanup };
      plugins.set(id, rec);
      const run = () => {
        try {
          const exported = typeof factory === 'function' ? factory(scoped.api) : null;
          if (exported && typeof exported === 'object') {
            rec.handlers = exported;
          }
          if (rec.handlers && typeof rec.handlers.mount === 'function') {
            rec.handlers.mount(scoped.api);
          }
        } catch (err) {
          post({ type: 'toast', message: '插件脚本执行失败 (' + id + '): ' + String(err), kind: 'error' });
        }
      };
      if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', run, { once: true });
      } else {
        run();
      }
    },
    _unmountPlugin(id) {
      const rec = plugins.get(id);
      if (!rec) return;
      try {
        if (rec.handlers && typeof rec.handlers.unmount === 'function') {
          rec.handlers.unmount();
        }
      } catch (_) {}
      try { rec.cleanup(); } catch (_) {}
      plugins.delete(id);
    },
    _invokeAction(id, actionId) {
      const rec = plugins.get(id);
      if (rec && rec.handlers && typeof rec.handlers.onAction === 'function') {
        try { rec.handlers.onAction(actionId); } catch (err) {
          post({ type: 'toast', message: '插件动作失败 (' + actionId + '): ' + String(err), kind: 'error' });
        }
      }
    },
    _extractSelection() {
      const text = (window.getSelection ? String(window.getSelection()) : '').trim();
      if (!text) {
        post({ type: 'toast', message: '请先在网页中选中要发送的文本', kind: 'info' });
        return;
      }
      post({ type: 'send_to_agent', title: document.title || 'Web 摘录', content: text });
    },
    _insertPrompt(text) {
      if (typeof text !== 'string' || !text) return;
      for (const rec of plugins.values()) {
        if (rec && rec.handlers && typeof rec.handlers.onReceivePrompt === 'function') {
          try {
            if (rec.handlers.onReceivePrompt({ text }) === true) return;
          } catch (_) {}
        }
      }
      const isVisible = (el) => {
        if (!el || el.closest('[hidden],[aria-hidden="true"]')) return false;
        const rect = el.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0;
      };
      const selectors = [
        'rich-textarea .ql-editor[contenteditable="true"]',
        '#prompt-textarea',
        '.input-area [contenteditable="true"]',
        'textarea:not([disabled]):not([readonly])',
        '[contenteditable="true"]'
      ];
      let target = null;
      for (const sel of selectors) {
        const list = document.querySelectorAll(sel);
        for (const el of list) {
          if (isVisible(el)) { target = el; break; }
        }
        if (target) break;
      }
      if (!target) {
        post({ type: 'toast', message: '未找到网页输入框，内容已复制到剪贴板，请直接 Ctrl+V 粘贴', kind: 'info' });
        return;
      }
      try {
        target.focus();
        if (target.tagName === 'TEXTAREA' || target.tagName === 'INPUT') {
          const proto = target.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
          const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
          const next = target.value ? target.value + '\n' + text : text;
          if (setter) setter.call(target, next);
          else target.value = next;
          target.dispatchEvent(new Event('input', { bubbles: true }));
          target.selectionStart = target.selectionEnd = target.value.length;
        } else {
          const sel = window.getSelection();
          if (sel) {
            const range = document.createRange();
            range.selectNodeContents(target);
            range.collapse(false);
            sel.removeAllRanges();
            sel.addRange(range);
          }
          const prefix = (target.innerText || '').trim() ? '\n' : '';
          document.execCommand('insertText', false, prefix + text);
        }
      } catch (err) {
        post({ type: 'toast', message: '自动填入失败，内容已复制到剪贴板，请 Ctrl+V 粘贴', kind: 'info' });
      }
    }
  };
})();
"#;

pub fn js_set_theme(is_dark: bool) -> String {
    let theme = if is_dark { "dark" } else { "light" };
    format!("window.__glint && window.__glint._setTheme({theme:?});")
}

pub fn js_apply_tweak(tweak: &WebTweakSpec, allow_script: bool) -> String {
    let key = serde_json::to_string(&tweak.runtime_key()).unwrap_or_else(|_| "\"\"".into());
    let css = serde_json::to_string(&tweak.combined_css()).unwrap_or_else(|_| "\"\"".into());
    let mut script = format!("window.__glint && window.__glint._applyStyle({key}, {css});\n");
    if allow_script
        && let Some(js) = &tweak.js
        && !js.trim().is_empty()
    {
        let settings = serde_json::to_string(&tweak.settings).unwrap_or_else(|_| "{}".into());
        // Emit a real JS function literal rather than `new Function(code)` so plugins execute
        // cleanly inside `DOMContentLoaded` callbacks on sites enforcing Trusted Types / strict CSP.
        script.push_str(&format!(
            "window.__glint && window.__glint._mountPluginFn({key}, function(glint) {{\n\"use strict\";\n{js}\n}}, {settings});\n"
        ));
    } else {
        script.push_str(&format!(
            "window.__glint && window.__glint._unmountPlugin({key});\n"
        ));
    }
    script
}

pub fn js_remove_tweak(runtime_key: &str) -> String {
    let key = serde_json::to_string(runtime_key).unwrap_or_else(|_| "\"\"".into());
    format!(
        "window.__glint && (window.__glint._unmountPlugin({key}), window.__glint._removeStyle({key}));"
    )
}

pub fn js_invoke_action(runtime_key: &str, action_id: &str) -> String {
    let key = serde_json::to_string(runtime_key).unwrap_or_else(|_| "\"\"".into());
    let action = serde_json::to_string(action_id).unwrap_or_else(|_| "\"\"".into());
    format!("window.__glint && window.__glint._invokeAction({key}, {action});")
}

pub fn js_extract_selection() -> &'static str {
    "window.__glint && window.__glint._extractSelection();"
}

pub fn js_insert_prompt(text: &str) -> String {
    let encoded = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    format!("window.__glint && window.__glint._insertPrompt({encoded});")
}

pub fn js_history_back() -> &'static str {
    "window.history.back();"
}

pub fn js_history_forward() -> &'static str {
    "window.history.forward();"
}

/// Build the initial script for a newly created WebView, combining the host runtime,
/// current theme, and all matching tweaks according to `allow_script` and each tweak's
/// host-level script capability.
pub fn build_init_script(
    is_dark: bool,
    page_url: &str,
    tweaks: &[WebTweakSpec],
    allow_script: bool,
) -> String {
    let mut script = String::with_capacity(HOST_RUNTIME_JS.len() + 512);
    script.push_str(HOST_RUNTIME_JS);
    script.push('\n');
    script.push_str(&js_set_theme(is_dark));
    script.push('\n');
    for tweak in tweaks {
        let script_ok = allow_script && tweak.allows_script_on(page_url);
        script.push_str(&js_apply_tweak(tweak, script_ok));
    }
    script
}
