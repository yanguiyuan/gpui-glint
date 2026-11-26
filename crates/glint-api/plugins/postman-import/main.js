// Postman Collection v2.0 / v2.1 importer for Glint API.
// Generic conversions:
// 1. Postman built-in dynamic variables ({{$timestamp}}, {{$guid}}, etc.) -> Glint template functions.
// 2. Simple prerequest variable assignments (unix seconds/ms, ISO time, UUID) -> Glint template functions.
// 3. Simple test-script JSON response assignments -> Glint post-action JSONPath extractors.
// 4. Non-trivial custom scripts -> surfaced as concise warnings.

function asText(value) {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (value && typeof value === "object" && typeof value.content === "string") {
    return value.content;
  }
  return "";
}

function sanitizeSegment(name) {
  const cleaned = asText(name).trim().replace(/\//g, "-");
  return cleaned || "未命名目录";
}

function kvLookup(list, key) {
  if (!Array.isArray(list)) {
    if (list && typeof list === "object" && key in list) return asText(list[key]);
    return "";
  }
  for (let i = 0; i < list.length; i++) {
    const item = list[i];
    if (item && item.key === key && item.disabled !== true) {
      return asText(item.value);
    }
  }
  return "";
}

function stripJsComments(code) {
  let out = "";
  let i = 0;
  const n = code.length;
  let quote = "";
  while (i < n) {
    const ch = code[i];
    const next = i + 1 < n ? code[i + 1] : "";
    if (quote) {
      out += ch;
      if (ch === "\\" && i + 1 < n) {
        out += next;
        i += 2;
        continue;
      }
      if (ch === quote) quote = "";
      i++;
      continue;
    }
    if (ch === "'" || ch === '"' || ch === "`") {
      quote = ch;
      out += ch;
      i++;
      continue;
    }
    if (ch === "/" && next === "/") {
      i += 2;
      while (i < n && code[i] !== "\n") i++;
      continue;
    }
    if (ch === "/" && next === "*") {
      i += 2;
      while (i + 1 < n && !(code[i] === "*" && code[i + 1] === "/")) i++;
      i += 2;
      continue;
    }
    out += ch;
    i++;
  }
  return out;
}

function readEventScript(events, listenName) {
  if (!Array.isArray(events)) return "";
  const parts = [];
  for (let i = 0; i < events.length; i++) {
    const ev = events[i];
    if (!ev || ev.listen !== listenName || !ev.script) continue;
    const exec = ev.script.exec;
    if (Array.isArray(exec)) {
      parts.push(exec.map(asText).join("\n"));
    } else if (typeof exec === "string") {
      parts.push(exec);
    }
  }
  return parts.join("\n").trim();
}

function classifyDynamicExpression(expr) {
  const compact = expr.replace(/\s+/g, "");
  // Unix timestamp in seconds
  if (
    /^Math\.(floor|round|trunc)\((Date\.now\(\)|newDate\(\)\.getTime\(\)|\+newDate\(\))\/1000\)$/.test(
      compact
    ) ||
    /^parseInt\((Date\.now\(\)|newDate\(\)\.getTime\(\))\/1000(,10)?\)$/.test(compact) ||
    /^moment\(\)\.unix\(\)$/.test(compact)
  ) {
    return "{{timestamp()}}";
  }
  // Unix timestamp in milliseconds
  if (
    compact === "Date.now()" ||
    compact === "newDate().getTime()" ||
    compact === "+newDate()" ||
    compact === "moment().valueOf()"
  ) {
    return "{{timestamp_ms()}}";
  }
  // ISO 8601 timestamp
  if (compact === "newDate().toISOString()" || compact === "moment().toISOString()") {
    return "{{now()}}";
  }
  // UUID v4
  if (
    compact === "crypto.randomUUID()" ||
    compact === "uuid.v4()" ||
    compact === "uuidv4()" ||
    /^pm\.variables\.replaceIn\(['"]\{\{\$(guid|randomUUID)\}\}['"]\)$/.test(compact)
  ) {
    return "{{uuid()}}";
  }
  return null;
}

// Extract generic variable -> Glint template mappings from a prerequest script.
// Returns { map: { varName: "{{fn()}}" }, hasUnconverted: boolean }.
function analyzePrerequestScript(rawCode) {
  const cleaned = stripJsComments(rawCode);
  const lines = cleaned
    .split(/\r?\n|;/)
    .map((line) => line.trim())
    .filter(Boolean);
  const map = Object.create(null);
  let hasUnconverted = false;
  const setRe =
    /^(?:pm\.(?:variables|environment|collectionVariables|globals)\.set|postman\.set(?:Environment|Global)Variable)\(\s*['"]([A-Za-z0-9_.-]+)['"]\s*,\s*(.+)\s*\)$/;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^console\.(log|info|debug|warn)\(/.test(line)) continue;
    const match = setRe.exec(line);
    if (match) {
      const varName = match[1];
      const mapped = classifyDynamicExpression(match[2].trim());
      if (mapped) {
        map[varName] = mapped;
        continue;
      }
    }
    hasUnconverted = true;
  }
  return { map, hasUnconverted };
}

// Extract generic JSONPath variable extractors from a Postman test script.
// Recognizes `const res = pm.response.json(); pm.environment.set('k', res.a.b);`
function analyzeTestScript(rawCode) {
  const cleaned = stripJsComments(rawCode);
  const lines = cleaned
    .split(/\r?\n|;/)
    .map((line) => line.trim())
    .filter(Boolean);
  const aliases = Object.create(null);
  const extractors = [];
  let hasUnconverted = false;
  const aliasRe =
    /^(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(?:pm\.response\.json\(\)|JSON\.parse\(\s*(?:responseBody|pm\.response\.text\(\))\s*\))$/;
  const setRe =
    /^(?:pm\.(?:variables|environment|collectionVariables|globals)\.set|postman\.set(?:Environment|Global)Variable)\(\s*['"]([A-Za-z0-9_.-]+)['"]\s*,\s*(.+)\s*\)$/;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^console\.(log|info|debug|warn)\(/.test(line)) continue;
    const aliasMatch = aliasRe.exec(line);
    if (aliasMatch) {
      aliases[aliasMatch[1]] = true;
      continue;
    }
    const setMatch = setRe.exec(line);
    if (setMatch) {
      const varName = setMatch[1];
      const expr = setMatch[2].trim();
      let pathExpr = null;
      if (expr.startsWith("pm.response.json().")) {
        pathExpr = expr.slice("pm.response.json().".length);
      } else {
        const dotIdx = expr.indexOf(".");
        if (dotIdx > 0 && aliases[expr.slice(0, dotIdx)]) {
          pathExpr = expr.slice(dotIdx + 1);
        }
      }
      if (pathExpr && /^[A-Za-z0-9_.$[\]]+$/.test(pathExpr)) {
        extractors.push({
          key: varName,
          value: "$." + pathExpr,
          enabled: true,
          note: "从 Postman 测试脚本转换",
        });
        continue;
      }
    }
    hasUnconverted = true;
  }
  return { extractors, hasUnconverted };
}

const POSTMAN_DYNAMIC_VARS = {
  $timestamp: "{{timestamp()}}",
  $isoTimestamp: "{{now()}}",
  $guid: "{{uuid()}}",
  $randomUUID: "{{uuid()}}",
  $randomInt: "{{random_int(0, 1000)}}",
  $randomFullName: "{{random_name()}}",
  $randomAlphaNumeric: "{{random_string(16)}}",
};

function applyTemplateReplacements(text, varMap, stats) {
  if (typeof text !== "string" || text.indexOf("{{") < 0) return text;
  return text.replace(/\{\{\s*([^}\s]+)\s*\}\}/g, (full, name) => {
    if (Object.prototype.hasOwnProperty.call(POSTMAN_DYNAMIC_VARS, name)) {
      stats.count += 1;
      return POSTMAN_DYNAMIC_VARS[name];
    }
    if (varMap && Object.prototype.hasOwnProperty.call(varMap, name)) {
      stats.count += 1;
      return varMap[name];
    }
    return full;
  });
}

function replacePairs(pairs, varMap, stats) {
  for (let i = 0; i < pairs.length; i++) {
    pairs[i].key = applyTemplateReplacements(pairs[i].key, varMap, stats);
    pairs[i].value = applyTemplateReplacements(pairs[i].value, varMap, stats);
  }
}

function parseAuth(auth) {
  if (!auth || typeof auth !== "object") return null;
  const type = asText(auth.type).toLowerCase();
  if (!type || type === "noauth") return null;
  if (type === "bearer") {
    const token = kvLookup(auth.bearer, "token");
    if (token) return { type: "bearer", token };
    return null;
  }
  if (type === "basic") {
    const username = kvLookup(auth.basic, "username");
    const password = kvLookup(auth.basic, "password");
    if (username || password) return { type: "basic", username, password };
    return null;
  }
  if (type === "apikey") {
    const key = kvLookup(auth.apikey, "key");
    const value = kvLookup(auth.apikey, "value");
    const loc = kvLookup(auth.apikey, "in").toLowerCase() || "header";
    if (key) return { type: "apikey", key, value, location: loc };
    return null;
  }
  return null;
}

function buildUrlAndParams(urlObj) {
  if (typeof urlObj === "string") {
    return { url: urlObj.trim(), params: [] };
  }
  if (!urlObj || typeof urlObj !== "object") {
    return { url: "", params: [] };
  }
  const params = [];
  if (Array.isArray(urlObj.query)) {
    for (let i = 0; i < urlObj.query.length; i++) {
      const q = urlObj.query[i];
      if (!q || typeof q !== "object") continue;
      const key = asText(q.key);
      const value = asText(q.value);
      if (!key && !value) continue;
      params.push({
        key,
        value,
        enabled: q.disabled !== true,
        note: asText(q.description),
      });
    }
  }

  let base = asText(urlObj.raw).trim();
  if (base) {
    if (params.length > 0) {
      const qIdx = base.indexOf("?");
      if (qIdx >= 0) {
        const hashIdx = base.indexOf("#", qIdx);
        base = hashIdx >= 0 ? base.slice(0, qIdx) + base.slice(hashIdx) : base.slice(0, qIdx);
      }
    }
    return { url: base, params };
  }

  let built = "";
  const protocol = asText(urlObj.protocol).trim();
  const host = Array.isArray(urlObj.host)
    ? urlObj.host.map(asText).filter(Boolean).join(".")
    : asText(urlObj.host).trim();
  const port = asText(urlObj.port).trim();
  const path = Array.isArray(urlObj.path)
    ? urlObj.path.map(asText).join("/")
    : asText(urlObj.path).trim().replace(/^\/+/, "");
  if (protocol && host) {
    built = protocol + "://" + host;
  } else if (host) {
    built = host;
  }
  if (port && built) {
    built += ":" + port;
  }
  if (path) {
    built += (built && !built.endsWith("/") ? "/" : "") + path;
  }
  return { url: built, params };
}

function parseBody(bodyObj) {
  if (!bodyObj || typeof bodyObj !== "object") {
    return { bodyFormat: "raw", body: "", form: [] };
  }
  const mode = asText(bodyObj.mode).toLowerCase();
  if (mode === "urlencoded" && Array.isArray(bodyObj.urlencoded)) {
    const form = [];
    for (let i = 0; i < bodyObj.urlencoded.length; i++) {
      const row = bodyObj.urlencoded[i];
      if (!row || typeof row !== "object") continue;
      const key = asText(row.key);
      const value = asText(row.value);
      if (!key && !value) continue;
      form.push({
        key,
        value,
        enabled: row.disabled !== true,
        note: asText(row.description),
      });
    }
    return { bodyFormat: "urlencoded", body: "", form };
  }
  if (mode === "formdata" && Array.isArray(bodyObj.formdata)) {
    const form = [];
    for (let i = 0; i < bodyObj.formdata.length; i++) {
      const row = bodyObj.formdata[i];
      if (!row || typeof row !== "object") continue;
      if (asText(row.type).toLowerCase() === "file") continue;
      const key = asText(row.key);
      const value = asText(row.value);
      if (!key && !value) continue;
      form.push({
        key,
        value,
        enabled: row.disabled !== true,
        note: asText(row.description),
      });
    }
    return { bodyFormat: "urlencoded", body: "", form };
  }
  const raw = asText(bodyObj.raw).replace(/\r\n/g, "\n");
  return { bodyFormat: "raw", body: raw, form: [] };
}

function mergeMaps(base, extra) {
  const out = Object.create(null);
  if (base) {
    const keys = Object.keys(base);
    for (let i = 0; i < keys.length; i++) out[keys[i]] = base[keys[i]];
  }
  if (extra) {
    const keys = Object.keys(extra);
    for (let i = 0; i < keys.length; i++) out[keys[i]] = extra[keys[i]];
  }
  return out;
}

glint.on("collection.import.postman", (payload) => {
  if (!payload || typeof payload.content !== "string") {
    throw new Error("缺少 Postman 集合文件内容");
  }
  let doc;
  try {
    doc = JSON.parse(payload.content);
  } catch (_) {
    throw new Error("文件不是有效的 JSON 格式");
  }
  if (!doc || typeof doc !== "object" || !Array.isArray(doc.item)) {
    throw new Error("不是有效的 Postman v2.0 / v2.1 集合文件（缺少 item 数组）");
  }

  const fallbackName = asText(payload.fileName)
    .replace(/\.postman_collection\.json$/i, "")
    .replace(/\.json$/i, "")
    .trim();
  const collectionName =
    (doc.info && typeof doc.info.name === "string" && doc.info.name.trim()) ||
    fallbackName ||
    "Postman 导入集合";

  const folders = [];
  const folderSet = Object.create(null);
  const requests = [];
  const warnings = [];
  const stats = { count: 0 };
  const rootAuth = parseAuth(doc.auth);
  const rootPre = analyzePrerequestScript(readEventScript(doc.event, "prerequest"));
  if (rootPre.hasUnconverted) {
    warnings.push("集合级包含自定义前置脚本，请在集合或请求的前置动作中配置对应插件");
  }

  function recordFolder(path) {
    if (!path || folderSet[path]) return;
    folderSet[path] = true;
    folders.push(path);
  }

  function walkItems(items, folderPath, inheritedAuth, inheritedVarMap) {
    if (!Array.isArray(items)) return;
    for (let i = 0; i < items.length; i++) {
      const entry = items[i];
      if (!entry || typeof entry !== "object") continue;
      const entryAuth = parseAuth(entry.auth) || inheritedAuth;
      const pre = analyzePrerequestScript(readEventScript(entry.event, "prerequest"));
      const varMap = mergeMaps(inheritedVarMap, pre.map);

      if (Array.isArray(entry.item) && !entry.request) {
        const seg = sanitizeSegment(entry.name);
        const nextFolder = folderPath ? folderPath + "/" + seg : seg;
        recordFolder(nextFolder);
        if (pre.hasUnconverted) {
          warnings.push("目录「" + nextFolder + "」包含自定义前置脚本");
        }
        walkItems(entry.item, nextFolder, entryAuth, varMap);
        continue;
      }
      if (!entry.request) continue;

      const req =
        typeof entry.request === "string" ? { method: "GET", url: entry.request } : entry.request;
      const method = (asText(req.method).trim() || "GET").toUpperCase();
      let { url, params } = buildUrlAndParams(req.url);
      const headers = [];
      if (Array.isArray(req.header)) {
        for (let j = 0; j < req.header.length; j++) {
          const h = req.header[j];
          if (!h || typeof h !== "object") continue;
          const key = asText(h.key).trim();
          const value = asText(h.value);
          if (!key && !value) continue;
          headers.push({
            key,
            value,
            enabled: h.disabled !== true,
            note: asText(h.description),
          });
        }
      }
      let { bodyFormat, body, form } = parseBody(req.body);
      let reqAuth = parseAuth(req.auth) || entryAuth;
      if (reqAuth && reqAuth.type === "apikey") {
        if (reqAuth.location === "query") {
          params.push({ key: reqAuth.key, value: reqAuth.value, enabled: true, note: "API Key" });
        } else {
          headers.push({ key: reqAuth.key, value: reqAuth.value, enabled: true, note: "API Key" });
        }
        reqAuth = null;
      }

      // Apply generic template replacements across URL, params, headers, body, form, auth.
      url = applyTemplateReplacements(url, varMap, stats);
      replacePairs(params, varMap, stats);
      replacePairs(headers, varMap, stats);
      replacePairs(form, varMap, stats);
      body = applyTemplateReplacements(body, varMap, stats);
      if (reqAuth) {
        if (reqAuth.type === "bearer") {
          reqAuth = {
            type: "bearer",
            token: applyTemplateReplacements(reqAuth.token, varMap, stats),
          };
        } else if (reqAuth.type === "basic") {
          reqAuth = {
            type: "basic",
            username: applyTemplateReplacements(reqAuth.username, varMap, stats),
            password: applyTemplateReplacements(reqAuth.password, varMap, stats),
          };
        }
      }

      const testAnalysis = analyzeTestScript(readEventScript(entry.event, "test"));
      const reqName = asText(entry.name).trim() || method + " " + (url || "未命名请求");
      if (pre.hasUnconverted && testAnalysis.hasUnconverted) {
        warnings.push("「" + reqName + "」含自定义前置与后置脚本");
      } else if (pre.hasUnconverted) {
        warnings.push("「" + reqName + "」含自定义前置脚本");
      } else if (testAnalysis.hasUnconverted) {
        warnings.push("「" + reqName + "」含自定义后置脚本");
      }

      requests.push({
        name: reqName,
        folder: folderPath,
        method,
        url,
        params,
        headers,
        bodyFormat,
        body,
        form,
        extractors: testAnalysis.extractors,
        auth: reqAuth,
      });
    }
  }

  walkItems(doc.item, "", rootAuth, rootPre.map);

  const variables = [];
  if (Array.isArray(doc.variable)) {
    for (let i = 0; i < doc.variable.length; i++) {
      const v = doc.variable[i];
      if (!v || typeof v !== "object" || v.disabled === true) continue;
      const key = asText(v.key).trim();
      if (!key) continue;
      variables.push({ key, value: asText(v.value) });
    }
  }

  return {
    name: collectionName,
    folders,
    variables,
    requests,
    warnings,
    convertedExpressions: stats.count,
  };
});
