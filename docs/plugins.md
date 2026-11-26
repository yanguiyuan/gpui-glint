# Reusable plugins

Enable the optional feature; ordinary UI-library consumers do not load Boa:

```toml
[dependencies]
gpui-glint = { path = "../gpui-glint", features = ["plugins"] }
```

```rust,ignore
use gpui_glint::{plugins::{Plugin, PluginRuntime, HostRegistry, Limits, Page}, components::{PluginPage, PluginPageEvent}};
```

The common runtime lives in `crates/glint-plugin` and has no GPUI or application service dependency. The main library re-exports the contract and owns `PluginPage`, the native renderer for validated declarative snapshots. Applications own plugin installation, enabled state, permission decisions, persistence, hook scheduling and their service implementations.

| Shared | Application-owned |
| --- | --- |
| Manifest, API version, contributions, pinned approvals | Supported hook names and contribution kinds |
| JSON host-call boundary, explicit grants | HTTP preparation, DB connections/queries |
| JS execution, generic crypto | KSO-1 and other business algorithms |
| Bounded page schema, native renderer/events | Where pages/commands appear, permission UI |

A database application registers `database.describe` under a metadata-read capability, invokes a page hook with a selected connection/table identifier, validates the resulting `Page` and mounts `PluginPage`. Subscribe to `PluginPageEvent`, route its action to a permitted hook and call `set_page` on the resulting snapshot. Plugins never receive connections, SQL executors, GPUI contexts or database credentials by default. Define separate capabilities for metadata, query, write and secret reads instead of a single unrestricted database permission.

The supplied `database_page` example produces a page with a refresh action and a native table using fixture metadata. V1 supports text, rows, columns, buttons and tables; editors, forms, dock registration, async hooks and hot reload are future extensions, not implemented APIs.

See `crates/glint-plugin/README.md` for contracts, execution limits and process supervision.

## Request actions

Glint API discovers `request.before-send` contributions from installed plugins. Each contribution supplies its own `id`, `title` and declared `hook`; one plugin can register multiple independently selectable actions. Request tabs display action titles and Switch controls, without plugin identities, versions or sources. Drag the left card handle to save request-local order. Only one card list is shown. Enabled actions execute in that order; disabling retains the saved binding. Existing requests pin their provider version and content; changed providers require explicit re-enabling. Plugin installation, versions, sources and permission declarations remain on the global plugin-management page.

```json
{"id":"sign-request","kind":"request.before-send","title":"WPS KSO-1 签名","hook":"request.before-send"}
```

Older manifests containing only `request.before-send` hooks are exposed as one legacy action. Older request approvals load as enabled action bindings. Installing a newer provider does not silently change already bound requests.

## OAuth presets

Glint API discovers inert `oauth.preset` contributions alongside request actions. The native OAuth editor lists the latest installed version in each plugin family under **授权预设**, as compact, single-line contribution titles. Plugin names and versions remain in plugin management. Selecting one copies its settings into a new connection with an empty Client ID; users enter their own credentials and explicitly start authorization. Existing request configurations do not depend on the plugin after copying. Removing a plugin removes its menu entries; refreshing or updating it does not modify copied settings.

The bundled `crates/glint-api/plugins/wps-oauth` is independent of `wps-kso1`. It has no hooks or capabilities and supplies this manifest:

```json
{
  "id": "com.wps.oauth",
  "name": "WPS 用户授权",
  "version": "1.0.0",
  "api_version": 1,
  "entry": "main.js",
  "capabilities": [],
  "hooks": [],
  "contributions": [{
    "id": "user-authorization",
    "kind": "oauth.preset",
    "title": "WPS 用户授权",
    "data": {
      "authorization_url": "https://openapi.wps.cn/oauth2/auth",
      "token_url": "https://openapi.wps.cn/oauth2/token",
      "scope": "kso.user_base.read",
      "pkce": false
    }
  }]
}
```

Keep an inert `main.js` (an empty file or comment) for the existing plugin-package format. Neither discovery nor selection executes it. Preset contributions omit `hook` and use validated `data`; existing hook contributions retain their serialization and approval fingerprints. The reusable contract accepts generic JSON data; interpretation and OAuth policy belong to Glint API.

`authorization_url` and `token_url` are required. Optional fields are `scope` (empty by default), `pkce` (true by default), `basic_auth` (false), `redirect_uri` (host loopback default), `manual_callback` (false), and `rolling_refresh_expiry` (false). The host accepts `refresh_expires_in` or `refresh_token_expires_in` from Token responses. By default, refresh cannot extend the original deadline; `rolling_refresh_expiry: true` uses the expiry reported with each newly rotated token, retaining the old deadline if the response omits expiry. This policy is copied and persisted with the connection. Endpoints require HTTPS, with HTTP permitted only for 127.0.0.1 development. Callback restrictions match the native OAuth editor. Client IDs, secrets, access tokens, unknown fields, and hook-driven presets are rejected. A plugin providing only presets must declare no hooks or capabilities; a plugin combining presets and request actions still needs the action permissions and separate request-level approval. The host retains the browser, state/PKCE verification, Token exchange/refresh and system credential store.

Custom presets use the same local plugin directory, refresh operation, signed registry packages and installation flow as request actions. Publishing a preset never embeds developer credentials.

## Agent tools in Glint Workbench

A Glint plugin can declare an `agent.tool` contribution. Install it through the existing local directory or registry, then choose **授权 Agent 调用此版本的工具** on its card in **插件管理**. Enabled, approved tools appear in the Agent's tool list when it starts a new turn. Workbench checks the installed version and content again before invoking a tool.

```json
{
  "id": "word-count",
  "kind": "agent.tool",
  "title": "Count words",
  "hook": "agent.word-count",
  "data": {
    "description": "Count whitespace-separated words in the supplied text.",
    "inputSchema": {
      "type": "object",
      "properties": { "text": { "type": "string" } },
      "required": ["text"]
    }
  }
}
```

Add `agent.word-count` to the manifest's `hooks` and register the handler in `main.js`. The schema describes the arguments to the model. The handler validates the fields it uses.

```js
glint.on("agent.word-count", (args) => {
  if (typeof args.text !== "string") return { error: "text must be a string" };
  const text = args.text.trim();
  return { words: text ? text.split(/\s+/).length : 0 };
});
```

Agent tools receive the argument object and return JSON through the isolated plugin worker. They run with zero host capabilities, including when the same plugin declares permissions for API request hooks. Changing the package content or version requires a new approval.

The independent bundled `crates/glint-api/plugins/feishu-oauth` preset uses Feishu's authorization endpoint `https://accounts.feishu.cn/open-apis/authen/v1/authorize` and v3 Token endpoint `https://accounts.feishu.cn/oauth/v3/token`, body client credentials, PKCE off, space-separated scopes, and `rolling_refresh_expiry: true`. Its default `offline_access` scope requires enabling the corresponding permission in the Feishu app; add the user permissions needed for your APIs and register the callback URL. See Feishu's [authorization code](https://open.feishu.cn/document/authentication-management/access-token/obtain-oauth-code) and [v3 Token](https://open.feishu.cn/document/uAjLw4CM/ukTMukTMukTM/authentication-management/access-token/get-user-access-token-v3) documentation.

## Presigned file uploads

Glint API discovers declarative `request.presigned-upload` contributions for two-step pre-signed uploads (such as S3/MinIO `upload_entry` endpoints). Like `oauth.preset`, a plugin declaring only `request.presigned-upload` needs no hooks, no capabilities, and an inert `main.js`. The host runs the local file picker, streams SHA-256 hashing, merges `file_name` / `file_size` / `checksum` into the current request's JSON body, executes step 1 through the normal request pipeline (auth, OAuth, proxy, `request.before-send` signing, post-actions), parses the returned upload target via JSONPath, and streams the file directly with `Content-Length` to the presigned URL.

Install a presigned upload plugin from a local directory via **插件管理 → 安装本地插件** (or via a plugin registry). Presigned upload plugins are managed under each request's **后置动作** tab: requests matching `request_match` activate automatically (and users can manually toggle any request on or off); only active requests surface the quick-upload shortcut on the **JSON / 原始** body toolbar. On completion the extracted identifier (e.g. `storage_key`) is copied to the clipboard and shown in an inline status bar.

All presigned upload fields (`request_match`, `request_fields`, `response` JSONPaths) use manifest values as defaults and can be customized per installation on the plugin detail page with live validation, SQLite persistence, and one-click reset.

## Plugin settings (`plugin.setting`)

Any plugin can declare configurable settings with defaults in its manifest:

```json
{
  "id": "gateway-prefix",
  "kind": "plugin.setting",
  "title": "网关前缀",
  "data": {
    "default": "/openapi",
    "description": "签名时需要剥离的网关路径前缀",
    "placeholder": "/path3/path4/openapi"
  }
}
```

Glint API renders these settings automatically on the plugin detail page (auto-saved to SQLite, with a **恢复默认** button). Script hooks read the effective value (override or manifest default) via `glint.host.call("setting.get", "gateway-prefix")`.

## Collection import plugins (`collection.import`)

A plugin can declare a `collection.import` contribution (requiring the `collection.import` capability and a hook) to convert external formats into Glint API collections. Enabled importers appear automatically in the sidebar collection menu (`···`). The host opens the file picker, passes `{ fileName, content }` to the isolated plugin worker, validates the returned `{ name, folders, variables, requests }` payload, and creates the collection, nested folders, collection variables, and requests atomically.

The bundled `crates/glint-api/plugins/postman-import` (`com.glint.postman-import`) plugin imports Postman Collection v2.0 / v2.1 JSON files, preserving nested folders, query parameters (including disabled items), headers, raw/urlencoded bodies, Bearer/Basic/API-Key auth, and collection variables. It also generically converts Postman dynamic variables (`{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$guid}}`, etc.) and common `prerequest` timestamp/UUID assignments into Glint template functions (`{{timestamp()}}`, `{{timestamp_ms()}}`, `{{now()}}`, `{{uuid()}}`), converts simple `test` JSON response assignments into Glint JSONPath extractors, and summarizes any remaining custom scripts in the import notice.
