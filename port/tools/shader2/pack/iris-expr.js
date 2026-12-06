// Original Gaius code (MIT). Iris/OptiFine shaders.properties custom uniform/variable expressions.
// Runs unchanged in Node and in the page; no DOM, WebGPU or toolchain dependency.
//
// Iris 26.1 IrisFunctions uses JOML getColumn for the first accessor.
// This follows runtime behavior, which differs from the row/column order in Iris Docs.
// For instance, gbufferProjection.2.1 is GLSL m[2][1] = column 2, row 1.
// Matrices supplied by callers are Float32Array in GLSL column-major order, so .col.row reads
// m[col * dim + row] (dim = 4 for mat4, 3 for mat3, 2 for mat2). [col][row] is equivalent.
// compileJs() state is per compiled program: smooth() history and the frame counter live there.
(function (root, factory) {
  if (typeof module === "object" && module && module.exports) module.exports = factory();
  else root.GaiusIrisExpr = factory();
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  const VERSION = 1;
  const PI = Math.PI;

  const SCALAR = new Set(["float", "int", "bool", "uint"]);
  const VEC_SIZE = {
    vec2: 2, vec3: 3, vec4: 4,
    ivec2: 2, ivec3: 3, ivec4: 4,
    uvec2: 2, uvec3: 3, uvec4: 4,
    bvec2: 2, bvec3: 3, bvec4: 4,
  };
  const MAT_DIM = {mat2: 2, mat3: 3, mat4: 4};
  const CONSTRUCTORS = new Set([
    "float", "int", "bool", "uint",
    "vec2", "vec3", "vec4", "ivec2", "ivec3", "ivec4",
    "uvec2", "uvec3", "uvec4", "bvec2", "bvec3", "bvec4",
    "mat2", "mat3", "mat4",
  ]);
  const TYPE_ALIASES = {
    double: "float", half: "float", uint: "int",
    vec2i: "ivec2", vec3i: "ivec3", vec4i: "ivec4",
  };

  // Built-in Iris names used by custom uniform expressions. Callers can extend or override this
  // map with {builtins: {name: "mat4", ...}}; unknown names are left as identifiers and default
  // to float for type inference.
  const BUILTIN_TYPES = Object.freeze({
    worldTime: "int", frameCounter: "int", frameTime: "float", frameTimeCounter: "float",
    viewWidth: "float", viewHeight: "float", aspectRatio: "float", near: "float", far: "float",
    rainStrength: "float", wetness: "float", sunAngle: "float", shadowAngle: "float",
    screenBrightness: "float", blindness: "float", nightVision: "float", darknessFactor: "float",
    cloudTime: "float", playerMood: "float", centerDepthSmooth: "float",
    isEyeInWater: "int", heldItemId: "int", heldItemId2: "int",
    heldBlockLightValue: "int", heldBlockLightValue2: "int", entityId: "int", blockEntityId: "int",
    moonPhase: "int", dimension: "int", biome: "int", renderStage: "int",
    eyeBrightness: "ivec2", eyeBrightnessSmooth: "ivec2", atlasSize: "ivec2",
    cameraPosition: "vec3", previousCameraPosition: "vec3",
    sunPosition: "vec3", moonPosition: "vec3", shadowLightPosition: "vec3",
    upPosition: "vec3", fogColor: "vec4", skyColor: "vec3", entityColor: "vec4",
    gbufferModelView: "mat4", gbufferModelViewInverse: "mat4",
    gbufferProjection: "mat4", gbufferProjectionInverse: "mat4",
    gbufferPreviousModelView: "mat4", gbufferPreviousProjection: "mat4",
    shadowModelView: "mat4", shadowModelViewInverse: "mat4",
    shadowProjection: "mat4", shadowProjectionInverse: "mat4",
    iris_gbModelView: "mat4", iris_gbModelViewProjection: "mat4", iris_gbNormalMatrix: "mat3",
    iris_TextureMatrix0: "mat4", iris_TextureMatrix1: "mat4",
    iris_FogColor: "vec4", iris_FogStart: "float", iris_FogEnd: "float",
    iris_FogDensity: "float", iris_FogScale: "float",
    alphaTestRef: "float", iris_AlphaTestRef: "float",
  });

  function normType(type) {
    let t = String(type == null ? "float" : type).trim().toLowerCase();
    if (Object.prototype.hasOwnProperty.call(TYPE_ALIASES, t)) t = TYPE_ALIASES[t];
    return t || "float";
  }
  function vecSize(type) { return Number(VEC_SIZE[normType(type)]) || 0; }
  function matDim(type) { return Number(MAT_DIM[normType(type)]) || 0; }
  function isScalar(type) { return SCALAR.has(normType(type)); }
  function compType(type) {
    const t = normType(type);
    if (t[0] === "b") return "bool";
    if (t[0] === "i" || t[0] === "u") return "int";
    return "float";
  }
  function vecOf(comp, n) {
    const c = normType(comp);
    if (c === "bool") return "bvec" + n;
    if (c === "int") return "ivec" + n;
    return "vec" + n;
  }
  function unifyScalar(a, b) {
    a = normType(a); b = normType(b);
    if (a === "float" || b === "float") return "float";
    if (a === "int" || b === "int") return "int";
    if (a === "bool" && b === "bool") return "bool";
    return "float";
  }
  function unifyType(a, b) {
    a = normType(a); b = normType(b);
    if (a === b) return a;
    const av = vecSize(a), bv = vecSize(b), am = matDim(a), bm = matDim(b);
    if (am || bm) return am && bm && am === bm ? a : "float";
    if (av && bv) return av === bv ? vecOf(unifyScalar(compType(a), compType(b)), av) : "float";
    if (av) return vecOf(unifyScalar(compType(a), b), av);
    if (bv) return vecOf(unifyScalar(a, compType(b)), bv);
    return unifyScalar(a, b);
  }

  // ---- tokenizer / parser -------------------------------------------------------------------
  const OPS2 = new Set(["&&", "||", "==", "!=", "<=", ">=", "<<", ">>"]);
  const OPS1 = new Set(["+", "-", "*", "/", "%", "^", "&", "|", "!", "~", "<", ">", "?", ":", "(", ")", "[", "]", ",", "."]);

  function tokenize(text) {
    const src = String(text == null ? "" : text);
    const tokens = [];
    let i = 0, prevEnd = -1;
    const prevIsExpr = () => {
      const p = tokens[tokens.length - 1];
      return !!p && (p.t === "id" || p.t === "num" || p.t === ")" || p.t === "]");
    };
    while (i < src.length) {
      const c = src[i];
      if (c === " " || c === "\t" || c === "\n" || c === "\r" || c === "\f") { i++; continue; }
      if (c === "." && i === prevEnd && prevIsExpr() && /[0-9]/.test(src[i + 1] || "")) {
        let j = i + 1, col = "";
        while (j < src.length && /[0-9]/.test(src[j])) col += src[j++];
        if (src[j] === "." && /[0-9]/.test(src[j + 1] || "")) {
          j++;
          let row = "";
          while (j < src.length && /[0-9]/.test(src[j])) row += src[j++];
          tokens.push({t: "matel", col: +col, row: +row, raw: src.slice(i, j), at: i});
          i = j; prevEnd = j;
          continue;
        }
        tokens.push({t: "element", v: +col, raw: src.slice(i, j), at: i});
        i = j; prevEnd = j;
        continue;
      }
      if (/[0-9]/.test(c) || (c === "." && /[0-9]/.test(src[i + 1] || ""))) {
        const m = /^(?:0[xX][0-9a-fA-F]+|(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)(?:[fFuU])?/.exec(src.slice(i));
        if (!m) throw new Error("bad number at " + i);
        const raw = m[0];
        const body = /^0[xX]/.test(raw) ? raw.replace(/[uU]$/, "") : raw.replace(/[fFuU]$/, "");
        const isHex = /^0[xX]/.test(body);
        const isFloat = !isHex && (/[.eE]/.test(body) || /[fF]$/.test(raw));
        const value = isHex ? parseInt(body, 16) : parseFloat(body);
        tokens.push({t: "num", v: value, raw, int: !isFloat, at: i});
        i += raw.length; prevEnd = i;
        continue;
      }
      if (/[A-Za-z_]/.test(c)) {
        let j = i + 1;
        while (j < src.length && /[A-Za-z0-9_]/.test(src[j])) j++;
        tokens.push({t: "id", v: src.slice(i, j), at: i});
        i = j; prevEnd = j;
        continue;
      }
      const two = src.slice(i, i + 2);
      if (OPS2.has(two)) { tokens.push({t: two, raw: two, at: i}); i += 2; prevEnd = i; continue; }
      if (OPS1.has(c)) { tokens.push({t: c, raw: c, at: i}); i++; prevEnd = i; continue; }
      throw new Error("unexpected character '" + c + "'");
    }
    tokens.push({t: "eof", at: src.length});
    return tokens;
  }

  const LEVELS = [["||"], ["&&"], ["|"], ["^"], ["&"], ["==", "!="], ["<", ">", "<=", ">="], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]];

  function Parser(tokens, source) {
    this.tokens = tokens;
    this.source = source;
    this.pos = 0;
  }
  Parser.prototype.peek = function () { return this.tokens[this.pos]; };
  Parser.prototype.eat = function (t) {
    if (this.peek().t === t) { this.pos++; return true; }
    return false;
  };
  Parser.prototype.expect = function (t) {
    if (!this.eat(t)) throw new Error("expected '" + t + "' in " + JSON.stringify(this.source));
  };
  Parser.prototype.parse = function () {
    const node = this.ternary();
    if (this.peek().t !== "eof") throw new Error("unexpected '" + this.peek().raw + "' in " + JSON.stringify(this.source));
    return node;
  };
  Parser.prototype.ternary = function () {
    const c = this.binary(0);
    if (this.eat("?")) {
      const a = this.ternary();
      this.expect(":");
      const b = this.ternary();
      return {k: "cond", c, a, b};
    }
    return c;
  };
  Parser.prototype.binary = function (level) {
    if (level >= LEVELS.length) return this.unary();
    let left = this.binary(level + 1);
    for (;;) {
      const t = this.peek().t;
      if (!LEVELS[level].includes(t)) return left;
      this.pos++;
      left = {k: "bin", op: t, a: left, b: this.binary(level + 1)};
    }
  };
  Parser.prototype.unary = function () {
    const t = this.peek().t;
    if (t === "+" || t === "-" || t === "!" || t === "~") {
      this.pos++;
      return {k: "un", op: t, x: this.unary()};
    }
    return this.postfix(this.primary());
  };
  Parser.prototype.postfix = function (node) {
    for (;;) {
      if (this.peek().t === "matel") {
        const tok = this.peek(); this.pos++;
        node = {k: "mat", x: node, col: tok.col, row: tok.row};
        continue;
      }
      if (this.peek().t === "element") {
        const tok = this.peek(); this.pos++;
        node = {k: "idx", x: node, i: {k: "num", v: tok.v, int: true, raw: String(tok.v)}};
        continue;
      }
      if (this.eat(".")) {
        const id = this.peek();
        if (id.t !== "id") throw new Error("expected swizzle after '.' in " + JSON.stringify(this.source));
        this.pos++;
        node = {k: "swiz", x: node, comps: id.v};
        continue;
      }
      if (this.eat("[")) {
        const idx = this.ternary();
        this.expect("]");
        node = {k: "idx", x: node, i: idx};
        continue;
      }
      return node;
    }
  };
  Parser.prototype.primary = function () {
    const t = this.peek();
    if (t.t === "num") { this.pos++; return {k: "num", v: t.v, int: t.int, raw: t.raw}; }
    if (t.t === "id") {
      this.pos++;
      if (t.v === "true" || t.v === "false") return {k: "num", v: t.v === "true" ? 1 : 0, int: false, bool: true, raw: t.v};
      if (t.v === "pi" || t.v === "PI") return {k: "num", v: PI, int: false, raw: String(PI)};
      if (this.eat("(")) {
        const args = [];
        if (!this.eat(")")) {
          for (;;) {
            args.push(this.ternary());
            if (this.eat(",")) continue;
            this.expect(")");
            break;
          }
        }
        return {k: "call", name: t.v, args};
      }
      return {k: "var", name: t.v};
    }
    if (t.t === "(") {
      this.pos++;
      const n = this.ternary();
      this.expect(")");
      return n;
    }
    throw new Error("unexpected '" + (t.raw || t.t) + "' in " + JSON.stringify(this.source));
  };

  function parseExpression(text) {
    const source = String(text == null ? "" : text).trim();
    if (!source) throw new Error("empty expression");
    return new Parser(tokenize(source), source).parse();
  }

  function collectRefs(node, out) {
    out = out || new Set();
    if (!node) return out;
    switch (node.k) {
      case "var": out.add(node.name); break;
      case "un": collectRefs(node.x, out); break;
      case "bin": collectRefs(node.a, out); collectRefs(node.b, out); break;
      case "cond": collectRefs(node.c, out); collectRefs(node.a, out); collectRefs(node.b, out); break;
      case "call": for (const a of node.args) collectRefs(a, out); break;
      case "mat": case "swiz": collectRefs(node.x, out); break;
      case "idx": collectRefs(node.x, out); collectRefs(node.i, out); break;
      default: break;
    }
    return out;
  }

  // ---- shaders.properties preprocessor ------------------------------------------------------
  function stripLineComment(text) {
    const s = String(text == null ? "" : text);
    let quote = false;
    for (let i = 0; i < s.length - 1; i++) {
      if (s[i] === '"' && s[i - 1] !== "\\") quote = !quote;
      if (!quote && s[i] === "/" && s[i + 1] === "/") return s.slice(0, i);
    }
    return s;
  }

  function evalConstNode(node, scope) {
    switch (node.k) {
      case "num": return node.bool ? (node.v ? 1 : 0) : node.v;
      case "var": return Object.prototype.hasOwnProperty.call(scope, node.name) ? scope[node.name] : 0;
      case "un": {
        const x = evalConstNode(node.x, scope);
        if (node.op === "-") return -x;
        if (node.op === "+") return +x;
        if (node.op === "!") return x ? 0 : 1;
        if (node.op === "~") return ~(x | 0);
        return 0;
      }
      case "bin": {
        const op = node.op;
        if (op === "&&") return evalConstNode(node.a, scope) && evalConstNode(node.b, scope) ? 1 : 0;
        if (op === "||") return evalConstNode(node.a, scope) || evalConstNode(node.b, scope) ? 1 : 0;
        const a = evalConstNode(node.a, scope), b = evalConstNode(node.b, scope);
        switch (op) {
          case "+": return a + b;
          case "-": return a - b;
          case "*": return a * b;
          case "/": return b === 0 ? 0 : a / b;
          case "%": return b === 0 ? 0 : (Number.isInteger(a) && Number.isInteger(b) ? a % b : a - b * Math.floor(a / b));
          case "^": return (a | 0) ^ (b | 0);
          case "&": return (a | 0) & (b | 0);
          case "|": return (a | 0) | (b | 0);
          case "<<": return (a | 0) << (b | 0);
          case ">>": return (a | 0) >> (b | 0);
          case "==": return a === b ? 1 : 0;
          case "!=": return a !== b ? 1 : 0;
          case "<": return a < b ? 1 : 0;
          case ">": return a > b ? 1 : 0;
          case "<=": return a <= b ? 1 : 0;
          case ">=": return a >= b ? 1 : 0;
          default: return 0;
        }
      }
      case "cond": return evalConstNode(node.c, scope) ? evalConstNode(node.a, scope) : evalConstNode(node.b, scope);
      case "call": {
        const args = node.args.map(a => evalConstNode(a, scope));
        switch (node.name.toLowerCase()) {
          case "float": return +args[0];
          case "int": return Math.trunc(args[0]);
          case "bool": return args[0] ? 1 : 0;
          case "min": return Math.min(...args);
          case "max": return Math.max(...args);
          case "abs": return Math.abs(args[0]);
          case "floor": return Math.floor(args[0]);
          case "ceil": return Math.ceil(args[0]);
          case "clamp": return Math.max(args[1], Math.min(args[2], args[0]));
          case "defined": return args[0] ? 1 : 0;
          default: return 0;
        }
      }
      default: return 0;
    }
  }

  function preprocessProperties(text, options) {
    const opts = options || {};
    const defines = new Map();
    const predefined = opts.predefined || opts.defines || {};
    for (const k of Object.keys(predefined)) defines.set(k, String(predefined[k] == null ? "" : predefined[k]));
    const errors = [], warnings = [], output = [];
    const src = String(text == null ? "" : text).replace(/\r\n?/g, "\n");

    const evalIf = (expr, line) => {
      let s = String(expr);
      s = s.replace(/\bdefined\s*(?:\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*\)|([A-Za-z_][A-Za-z0-9_]*))/g, (m, a, b) => defines.has(a || b) ? "1" : "0");
      s = expandDefines(s, defines);
      try {
        return !!evalConstNode(parseExpression(s), Object.create(null));
      } catch (e) {
        errors.push({line, message: "bad #if expression: " + e.message});
        return false;
      }
    };

    const lines = src.split("\n");
    const stack = [];
    const active = () => stack.every(f => f.active);
    const logical = [];
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      let odd = 0;
      for (let j = line.length - 1; j >= 0 && line[j] === "\\"; j--) odd++;
      if (odd & 1) {
        logical.push(line.slice(0, -1) + " ");
        continue;
      }
      logical.push(line);
      const full = logical.join("");
      const lineNo = i + 1;
      logical.length = 0;
      const trimmed = full.trim();
      if (trimmed.startsWith("#")) {
        const m = /^#\s*([A-Za-z_][A-Za-z0-9_]*)(.*)$/.exec(trimmed);
        if (!m) { if (active()) output.push(full); continue; }
        const kw = m[1], rest = stripLineComment(m[2]).trim();
        switch (kw) {
          case "if": case "ifdef": case "ifndef": {
            const parent = active();
            let cond = false;
            if (parent) {
              if (kw === "ifdef") cond = defines.has(rest.split(/\s+/)[0] || "");
              else if (kw === "ifndef") cond = !defines.has(rest.split(/\s+/)[0] || "");
              else cond = evalIf(rest, lineNo);
            }
            stack.push({parent, active: parent && cond, taken: parent && cond});
            break;
          }
          case "elif": {
            const f = stack[stack.length - 1];
            if (!f) { errors.push({line: lineNo, message: "#elif without #if"}); break; }
            if (f.parent && !f.taken) {
              const cond = evalIf(rest, lineNo);
              f.active = cond;
              f.taken = cond;
            } else f.active = false;
            break;
          }
          case "else": {
            const f = stack[stack.length - 1];
            if (!f) { errors.push({line: lineNo, message: "#else without #if"}); break; }
            f.active = f.parent && !f.taken;
            f.taken = f.taken || f.active;
            break;
          }
          case "endif":
            if (!stack.length) errors.push({line: lineNo, message: "#endif without #if"});
            else stack.pop();
            break;
          case "define": {
            if (!active()) break;
            const dm = /^([A-Za-z_][A-Za-z0-9_]*)([\s\S]*)$/.exec(rest);
            if (!dm) { warnings.push({line: lineNo, message: "malformed #define"}); break; }
            if (opts.keepDefines) output.push(full);
            if (rest[dm[1].length] === "(") {
              warnings.push({line: lineNo, message: "function-like #define ignored: " + dm[1]});
              break;
            }
            defines.set(dm[1], dm[2].trim());
            break;
          }
          case "undef":
            if (active()) {
              defines.delete(rest.split(/\s+/)[0] || "");
              if (opts.keepDefines) output.push(full);
            }
            break;
          case "include":
            if (active()) warnings.push({line: lineNo, message: "#include left to the caller: " + rest});
            break;
          default:
            if (active()) output.push(full);
            break;
        }
      } else if (active()) {
        output.push(expandProperty(full, defines));
      }
    }
    if (stack.length) errors.push({line: lines.length, message: "unterminated #if"});
    return {text: output.join("\n"), defines: Object.fromEntries(defines), errors, warnings};
  }

  function expandDefines(text, defines, active = new Set()) {
    return text.replace(/\b[A-Za-z_][A-Za-z0-9_]*\b/g, name => {
      if (!defines.has(name) || active.has(name) || active.size >= 32) return name;
      const value = defines.get(name);
      const replacement = value == null || value === "" ? "1" : String(value);
      return "(" + expandDefines(replacement, defines, new Set([...active, name])) + ")";
    });
  }

  function expandProperty(line, defines) {
    const match = /^(\s*(?:uniform|variable)\.[^=:]+[=:])(.*)$/i.exec(line);
    return match ? match[1] + expandDefines(match[2], defines) : line;
  }

  // ---- shaders.properties parsing -----------------------------------------------------------
  function typeLength(type) {
    const t = normType(type);
    if (VEC_SIZE[t]) return VEC_SIZE[t];
    if (MAT_DIM[t]) return MAT_DIM[t] * MAT_DIM[t];
    return 1;
  }

  function parseProperties(text, options) {
    const opts = options || {};
    let src = String(text == null ? "" : text).replace(/\r\n?/g, "\n");
    const items = [], errors = [];
    const defines = new Map(Object.entries(opts.predefined || {}));
    if (opts.preprocess) {
      const preprocessed = preprocessProperties(src, opts);
      src = preprocessed.text;
      errors.push(...preprocessed.errors);
      defines.clear();
    }
    const pushEntry = (raw, line) => {
      const l = raw.trim();
      if (!l || l[0] === "#" || l[0] === "!") return;
      let sep = -1;
      for (let i = 0; i < l.length; i++) {
        if (l[i] === "\\") i++;
        else if (l[i] === "=" || l[i] === ":") { sep = i; break; }
      }
      if (sep < 0) return;
      const key = l.slice(0, sep).trim().replace(/\\(.)/g, "$1");
      const value = l.slice(sep + 1).trim();
      const match = /^(uniform|variable)\.([^.]+)\.(.*)$/i.exec(key);
      if (!match) return;
      const kind = match[1].toLowerCase();
      const type = normType(match[2]);
      const name = match[3].trim();
      if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name) || /^(?:gl_|__)/.test(name)) {
        errors.push({line, key, message: "invalid custom uniform name '" + name + "'"});
        return;
      }
      if (!SCALAR.has(type) && !VEC_SIZE[type] && !MAT_DIM[type]) {
        errors.push({line, key, message: "unknown custom uniform type '" + match[2] + "'"});
        return;
      }
      let ast = null;
      try {
        ast = parseExpression(expandDefines(value, defines));
      } catch (e) {
        errors.push({line, key, message: e.message});
      }
      items.push({kind, type, name, source: value, ast, line});
    };

    let logical = "", continuing = false, startLine = 0;
    const lines = src.split("\n");
    for (let i = 0; i < lines.length; i++) {
      let line = lines[i];
      if (!continuing) {
        const trimmed = line.replace(/^[ \t\f]+/, "");
        if (!trimmed || trimmed[0] === "#" || trimmed[0] === "!") continue;
        startLine = i + 1;
      } else {
        line = line.replace(/^[ \t\f]+/, "");
      }
      let odd = 0;
      for (let j = line.length - 1; j >= 0 && line[j] === "\\"; j--) odd++;
      if (odd & 1) {
        logical += line.slice(0, -1);
        if (!/\s$/.test(logical)) logical += " ";
        continuing = true;
        continue;
      }
      logical += line;
      pushEntry(logical, startLine);
      logical = ""; continuing = false;
    }
    if (logical) pushEntry(logical, startLine);
    return {items, errors};
  }

  // ---- type inference -----------------------------------------------------------------------
  // Two/three-argument overloads with a literal first argument use the Iris legacy ID form.
  function smoothTarget(args) {
    let first = args[0];
    while (first && first.k === "un" && ["+", "-"].includes(first.op)) first = first.x;
    return args.length === 4 || (args.length > 1 && first?.k === "num" && !first.bool) ? 1 : 0;
  }

  function builtinType(name, ctx) {
    if (ctx.builtins && typeof ctx.builtins.has === "function" && ctx.builtins.has(name)) return normType(ctx.builtins.get(name));
    if (ctx.builtins && Object.prototype.hasOwnProperty.call(ctx.builtins, name)) return normType(ctx.builtins[name]);
    return "float";
  }

  function inferCall(name, args, ctx) {
    const fn = name.toLowerCase();
    const at = i => args[i] ? inferNode(args[i], ctx) : "float";
    if (CONSTRUCTORS.has(fn)) return normType(fn);
    switch (fn) {
      case "if": {
        let t = null;
        for (let i = 1; i < args.length; i += 2) t = t ? unifyType(t, at(i)) : at(i);
        if (args.length % 2 === 1) t = t ? unifyType(t, at(args.length - 1)) : at(args.length - 1);
        return t || "float";
      }
      case "smooth": return unifyType(at(smoothTarget(args)), "float");
      case "random": return "float";
      case "randomint": return "int";
      case "between": case "equals": case "in": return "bool";
      case "length": case "distance": case "dot": case "determinant": return "float";
      case "cross": return "vec3";
      case "normalize": case "reflect": case "refract": return at(0);
      case "transpose": case "inverse": return at(0);
      case "min": case "max": case "clamp": {
        let t = "float";
        for (let i = 0; i < args.length; i++) t = unifyType(t, at(i));
        return t;
      }
      case "mix": case "lerp": return unifyType(unifyType(at(0), at(1)), "float");
      case "step": case "edge": return unifyType(unifyType(at(0), at(1)), "float");
      case "smoothstep": return unifyType(unifyType(at(0), unifyType(at(1), at(2))), "float");
      case "fmod": case "mod": return unifyType(unifyType(at(0), at(1)), "float");
      case "abs": case "sign": case "signum": return at(0);
      case "bool": return "bool";
      case "int": return "int";
      case "float": return "float";
      default: return args.length ? unifyType(at(0), "float") : "float";
    }
  }

  function inferNode(node, ctx) {
    if (!node) return "float";
    if (ctx && ctx.typeCache && ctx.typeCache.has(node)) return ctx.typeCache.get(node);
    let t;
    switch (node.k) {
      case "num": t = node.bool ? "bool" : node.int ? "int" : "float"; break;
      case "var": {
        const item = ctx.custom.get(node.name);
        t = item ? normType(item.type) : builtinType(node.name, ctx);
        break;
      }
      case "un": t = node.op === "!" ? "bool" : node.op === "~" ? "int" : inferNode(node.x, ctx); break;
      case "bin": {
        const ta = inferNode(node.a, ctx), tb = inferNode(node.b, ctx);
        if (node.op === "&&" || node.op === "||" || ["==", "!=", "<", ">", "<=", ">="].includes(node.op)) t = "bool";
        else if (["^", "&", "|", "<<", ">>"].includes(node.op)) {
          const n = vecSize(ta) || vecSize(tb);
          t = n ? vecOf("int", n) : "int";
        } else if (node.op === "%") t = unifyType(ta, tb);
        else if (node.op === "*") {
          const am = matDim(ta), bm = matDim(tb), av = vecSize(ta), bv = vecSize(tb);
          if (am && bm) t = am === bm ? ta : "float";
          else if (am && bv) t = am === bv ? vecOf("float", bv) : "float";
          else if (av && bm) t = av === bm ? vecOf("float", av) : "float";
          else if (am || bm) t = am ? ta : tb;
          else t = unifyType(ta, tb);
        } else if ((node.op === "+" || node.op === "-" || node.op === "/") && (matDim(ta) || matDim(tb))) {
          t = matDim(ta) ? ta : tb;
        } else if (node.op === "/") t = unifyType(unifyType(ta, tb), "float");
        else t = unifyType(ta, tb);
        break;
      }
      case "cond": t = unifyType(inferNode(node.a, ctx), inferNode(node.b, ctx)); break;
      case "call": t = inferCall(node.name, node.args, ctx); break;
      case "mat": t = "float"; break;
      case "idx": {
        const xt = inferNode(node.x, ctx), d = matDim(xt);
        t = d ? vecOf("float", d) : vecSize(xt) ? compType(xt) : "float";
        break;
      }
      case "swiz": {
        const xt = inferNode(node.x, ctx);
        const n = String(node.comps || "x").replace(/[^xyzwrgbastpq]/g, "").length || 1;
        t = n === 1 ? compType(xt) : vecOf(compType(xt), Math.min(4, n));
        break;
      }
      default: t = "float";
    }
    if (ctx && ctx.typeCache) ctx.typeCache.set(node, t);
    return t;
  }

  function zeroGlsl(type) {
    const t = normType(type);
    if (t === "bool") return "false";
    if (t === "int" || t === "uint") return "0";
    if (MAT_DIM[t]) return t + "(1.0)";
    if (VEC_SIZE[t]) return t + "(" + (compType(t) === "bool" ? "false" : compType(t) === "int" ? "0" : "0.0") + ")";
    return "0.0";
  }

  function swizzleOf(n) { return ["x", "y", "z", "w"].slice(0, n).join(""); }

  function glslCast(code, from, to) {
    from = normType(from); to = normType(to);
    if (from === to) return code;
    const fv = vecSize(from), tv = vecSize(to), fm = matDim(from), tm = matDim(to);
    if (to === "bool") {
      if (fv) return "(" + code + ").x != " + (compType(from) === "bool" ? "false" : "0");
      if (from === "bool") return code;
      if (fm) return "((" + code + ")[0][0] != 0.0)";
      return "(" + code + " != 0)";
    }
    if (to === "float") {
      if (fv) return "float((" + code + ").x)";
      if (fm) return "float((" + code + ")[0][0])";
      return "float(" + code + ")";
    }
    if (to === "int") {
      if (fv) return "int((" + code + ").x)";
      if (fm) return "int((" + code + ")[0][0])";
      return "int(" + code + ")";
    }
    if (tv) {
      const tc = compType(to);
      if (fv) {
        if (fv === tv) return to + "(" + code + ")";
        if (tv < fv) return to + "((" + code + ")." + swizzleOf(tv) + ")";
        const parts = [];
        for (let i = 0; i < fv; i++) parts.push("(" + code + ")." + "xyzw"[i]);
        for (let i = fv; i < tv; i++) parts.push(tc === "bool" ? "false" : tc === "int" ? "0" : "0.0");
        return to + "(" + parts.join(", ") + ")";
      }
      if (from === "bool") return to + "(" + code + " ? 1 : 0)";
      return to + "(" + code + ")";
    }
    if (tm) return to + "(" + code + ")";
    return code;
  }

  function boolGlsl(code, type) { return glslCast(code, type, "bool"); }
  function intGlsl(code, type) { return glslCast(code, type, "int"); }
  function floatGlsl(code, type) { return glslCast(code, type, "float"); }

  function makeContext(items, options) {
    const opts = options || {};
    const custom = new Map();
    for (const item of items) if (item && item.name) custom.set(item.name, item);
    const extra = opts.builtins instanceof Map ? Object.fromEntries(opts.builtins) : opts.builtins;
    const builtins = {...BUILTIN_TYPES, ...extra};
    return {custom, builtins, typeCache: new WeakMap(), inline: new Map(), inlineStack: [], unsupported: [], currentName: ""};
  }

  function inlineVariable(item, ctx) {
    if (ctx.inline.has(item.name)) return ctx.inline.get(item.name);
    if (ctx.inlineStack.includes(item.name)) return {code: zeroGlsl(item.type), type: normType(item.type)};
    ctx.inlineStack.push(item.name);
    const value = glslNode(item.ast, ctx);
    ctx.inlineStack.pop();
    const result = {code: glslCast(value.code, value.type, item.type), type: normType(item.type)};
    ctx.inline.set(item.name, result);
    return result;
  }

  function unsupported(ctx, fn, fallback, reason) {
    const key = ctx.currentName + "|" + fn;
    if (!ctx.unsupported.some(e => e.key === key)) {
      ctx.unsupported.push({key, name: ctx.currentName, function: fn, reason: reason || "not expressible as a pure GLSL expression", fallback});
    }
  }

// ---- GLSL generation ----------------------------------------------------------------------
  function glslNode(node, ctx) {
    if (!node) return {code: "0.0", type: "float"};
    const type = inferNode(node, ctx);
    switch (node.k) {
      case "num": {
        if (type === "bool") return {code: node.v ? "true" : "false", type};
        if (type === "int") return {code: String(Math.trunc(node.v)), type};
        let s = String(node.v);
        if (!/[.eE]/.test(s)) s += ".0";
        return {code: s, type};
      }
      case "var": {
        const item = ctx.custom.get(node.name);
        if (item) {
          if (item.kind === "variable") return inlineVariable(item, ctx);
          return {code: node.name, type: normType(item.type)};
        }
        return {code: node.name, type: inferNode(node, ctx)};
      }
      case "un": {
        const x = glslNode(node.x, ctx);
        if (node.op === "!") return {code: "(! " + boolGlsl(x.code, x.type) + ")", type: "bool"};
        if (node.op === "~") return {code: "(~" + intGlsl(x.code, x.type) + ")", type: "int"};
        return {code: "(" + node.op + x.code + ")", type};
      }
      case "bin": return glslBinary(node, ctx);
      case "cond": {
        const c = glslNode(node.c, ctx), a = glslNode(node.a, ctx), b = glslNode(node.b, ctx);
        return {code: "(" + boolGlsl(c.code, c.type) + " ? " + glslCast(a.code, a.type, type) + " : " + glslCast(b.code, b.type, type) + ")", type};
      }
      case "call": return glslCall(node, ctx);
      case "mat": {
        const x = glslNode(node.x, ctx);
        return {code: "(" + x.code + ")[" + node.col + "][" + node.row + "]", type: "float"};
      }
      case "idx": {
        const x = glslNode(node.x, ctx), i = glslNode(node.i, ctx);
        return {code: "(" + x.code + ")[" + intGlsl(i.code, i.type) + "]", type};
      }
      case "swiz": {
        const x = glslNode(node.x, ctx);
        const comps = String(node.comps || "x").replace(/[^xyzwrgbastpq]/g, "");
        return {code: "(" + x.code + ")." + comps, type};
      }
      default: return {code: "0.0", type: "float"};
    }
  }

  function splatScalar(code, from, targetType) {
    const tv = vecSize(targetType), fv = vecSize(from);
    if (!tv || fv) return code;
    return targetType + "(" + glslCast(code, from, compType(targetType)) + ")";
  }

  function glslBinary(node, ctx) {
    const op = node.op;
    const A = glslNode(node.a, ctx), B = glslNode(node.b, ctx);
    const type = inferNode(node, ctx);
    if (op === "&&" || op === "||") return {code: "(" + boolGlsl(A.code, A.type) + " " + op + " " + boolGlsl(B.code, B.type) + ")", type: "bool"};
    if (["==", "!=", "<", ">", "<=", ">="].includes(op)) {
      const common = unifyType(A.type, B.type);
      return {code: "(" + glslCast(A.code, A.type, common) + " " + op + " " + glslCast(B.code, B.type, common) + ")", type: "bool"};
    }
    if (op === "^" || op === "&" || op === "|" || op === "<<" || op === ">>") {
      const n = vecSize(type);
      const target = n ? vecOf("int", n) : "int";
      return {code: "(" + glslCast(A.code, A.type, target) + " " + op + " " + glslCast(B.code, B.type, target) + ")", type};
    }
    if (op === "%") {
      const a = glslCast(A.code, A.type, type), b = glslCast(B.code, B.type, type);
      if (type === "int" || (vecSize(type) && compType(type) === "int")) return {code: "(" + a + " % " + b + ")", type};
      // Iris % truncates the quotient. fmod() separately uses floor modulo.
      return {code: "(" + a + " - (" + b + ") * trunc((" + a + ") / (" + b + ")))", type};
    }
    const am = matDim(A.type), bm = matDim(B.type), av = vecSize(A.type), bv = vecSize(B.type);
    if (am || bm) {
      if (op === "*") return {code: "(" + A.code + " * " + B.code + ")", type};
      if ((op === "+" || op === "-" || op === "/") && am === bm) return {code: "(" + A.code + " " + op + " " + B.code + ")", type};
      return {code: "(" + glslCast(A.code, A.type, type) + " " + op + " " + glslCast(B.code, B.type, type) + ")", type};
    }
    if ((op === "+" || op === "-") && ((av && !bv) || (!av && bv))) {
      const n = av || bv, target = vecOf(unifyScalar(compType(A.type), compType(B.type)), n);
      return {code: "(" + glslCast(splatScalar(A.code, A.type, target), A.type, target) + " " + op + " " + glslCast(splatScalar(B.code, B.type, target), B.type, target) + ")", type};
    }
    const common = type;
    return {code: "(" + glslCast(A.code, A.type, common) + " " + op + " " + glslCast(B.code, B.type, common) + ")", type};
  }

  function floatArgs(args, ctx) {
    return args.map(a => { const g = glslNode(a, ctx); return floatGlsl(g.code, g.type); });
  }

  function glslCall(node, ctx) {
    const name = node.name.toLowerCase();
    const args = node.args;
    const type = inferNode(node, ctx);
    if (CONSTRUCTORS.has(name)) {
      if (name === "float" || name === "int" || name === "bool") {
        const a = glslNode(args[0], ctx);
        return {code: glslCast(a.code, a.type, name), type: name};
      }
      const codes = args.map(a => glslNode(a, ctx));
      return {code: name + "(" + codes.map(g => g.code).join(", ") + ")", type: name};
    }
    if (name === "if") {
      const pairs = [];
      let def = null;
      for (let i = 0; i + 1 < args.length; i += 2) pairs.push([glslNode(args[i], ctx), glslNode(args[i + 1], ctx)]);
      if (args.length % 2 === 1) def = glslNode(args[args.length - 1], ctx);
      let tail = def ? glslCast(def.code, def.type, type) : zeroGlsl(type);
      for (let i = pairs.length - 1; i >= 0; i--) {
        const c = pairs[i][0], v = pairs[i][1];
        tail = "(" + boolGlsl(c.code, c.type) + " ? " + glslCast(v.code, v.type, type) + " : " + tail + ")";
      }
      return {code: tail, type};
    }
    if (name === "smooth") {
      const fallback = zeroGlsl(type);
      unsupported(ctx, "smooth", fallback, "needs CPU-side frame state");
      return {code: fallback, type};
    }
    if (name === "random" || name === "randomint") {
      const fallback = zeroGlsl(type);
      unsupported(ctx, node.name, fallback, "per-frame CPU random value");
      return {code: fallback, type};
    }
    if (name === "defined") {
      unsupported(ctx, "defined", "0.0", "preprocessor-only function");
      return {code: "0.0", type: "float"};
    }
    if (name === "fmod" || name === "mod") {
      const a = glslNode(args[0], ctx), b = glslNode(args[1], ctx);
      return {code: "mod(" + glslCast(a.code, a.type, type) + ", " + glslCast(b.code, b.type, type) + ")", type};
    }
    if (name === "atan2" || (name === "atan" && args.length > 1)) {
      const a = glslNode(args[0], ctx), b = glslNode(args[1], ctx);
      return {code: "atan(" + floatGlsl(a.code, a.type) + ", " + floatGlsl(b.code, b.type) + ")", type: "float"};
    }
    if (name === "lerp" || name === "mix") {
      const a = glslNode(args[0], ctx), b = glslNode(args[1], ctx), t = glslNode(args[2], ctx);
      const common = type;
      return {code: "mix(" + glslCast(a.code, a.type, common) + ", " + glslCast(b.code, b.type, common) + ", " + glslCast(t.code, t.type, common) + ")", type: common};
    }
    if (name === "min" || name === "max" || name === "clamp") {
      let common = "float";
      for (const a of args) common = unifyType(common, inferNode(a, ctx));
      const parts = args.map(a => { const g = glslNode(a, ctx); return glslCast(g.code, g.type, common); });
      const code = name === "clamp" ? "clamp(" + parts.join(", ") + ")"
        : parts.reduce((a, b) => name + "(" + a + ", " + b + ")");
      return {code, type: common};
    }
    if (name === "step" || name === "edge" || name === "smoothstep") {
      const parts = args.map(a => { const g = glslNode(a, ctx); return glslCast(g.code, g.type, type); });
      return {code: (name === "edge" ? "step" : name) + "(" + parts.join(", ") + ")", type};
    }
    if (name === "log" && args.length === 2) {
      const [base, value] = floatArgs(args, ctx);
      return {code: "(log(" + value + ") / log(" + base + "))", type: "float"};
    }
    if (name === "between" || name === "equals" || name === "in") {
      const [a, b, c, ...rest] = floatArgs(args, ctx);
      let code;
      if (name === "between") code = `${a} >= ${b} && ${a} <= ${c}`;
      else if (name === "equals") code = `abs(${a} - (${b})) <= ${c}`;
      else code = [b, c, ...rest].filter(x => x !== undefined).map(x => `${a} == ${x}`).join(" || ");
      return {code: "(" + code + ")", type};
    }
    if (name === "frac") return {code: "fract(" + floatArgs(args, ctx).join(", ") + ")", type: "float"};
    if (name === "torad" || name === "radians") return {code: "radians(" + floatArgs(args, ctx).join(", ") + ")", type: "float"};
    if (name === "todeg" || name === "degrees") return {code: "degrees(" + floatArgs(args, ctx).join(", ") + ")", type: "float"};
    if (name === "signum") return {code: "sign(" + floatArgs(args, ctx).join(", ") + ")", type: "float"};
    if (name === "exp10") return {code: "pow(10.0, " + floatArgs(args, ctx)[0] + ")", type: "float"};
    if (name === "log10") return {code: "(log(" + floatArgs(args, ctx)[0] + ") * 0.4342944819032518)", type: "float"};
    if (name === "hypot") {
      const a = floatArgs(args, ctx);
      return {code: "sqrt(" + a[0] + " * " + a[0] + " + " + a[1] + " * " + a[1] + ")", type: "float"};
    }
    if (name === "saturate") return {code: "clamp(" + floatArgs(args, ctx)[0] + ", 0.0, 1.0)", type: "float"};
    if (name === "length" || name === "distance" || name === "dot") {
      const codes = args.map(a => glslNode(a, ctx));
      const common = codes.length > 1 ? unifyType(codes[0].type, codes[1].type) : codes[0].type;
      return {code: name + "(" + codes.map(g => glslCast(g.code, g.type, common)).join(", ") + ")", type: "float"};
    }
    if (name === "cross") {
      const codes = args.map(a => glslNode(a, ctx));
      return {code: "cross(" + codes.map(g => g.code).join(", ") + ")", type: "vec3"};
    }
    if (name === "normalize" || name === "reflect" || name === "refract") {
      const codes = args.map(a => glslNode(a, ctx));
      const common = unifyType(codes[0].type, codes[1] ? codes[1].type : codes[0].type);
      return {code: name + "(" + codes.map(g => glslCast(g.code, g.type, common)).join(", ") + ")", type: unifyType(common, type)};
    }
    if (name === "transpose" || name === "inverse" || name === "determinant") {
      const g = glslNode(args[0], ctx);
      return {code: name + "(" + g.code + ")", type: name === "determinant" ? "float" : g.type};
    }
    const pureFloat = new Set(["sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "exp", "exp2", "log", "log2", "sqrt", "inversesqrt", "pow", "floor", "ceil", "round", "trunc", "fract", "abs", "sign"]);
    if (pureFloat.has(name)) {
      const parts = args.map(a => { const g = glslNode(a, ctx); return glslCast(g.code, g.type, type); });
      return {code: name + "(" + parts.join(", ") + ")", type};
    }
    unsupported(ctx, name, zeroGlsl(type), "unknown function");
    return {code: zeroGlsl(type), type};
  }

  function toGlsl(items, options) {
    const opts = options || {};
    const ctx = makeContext(items || [], opts);
    const definitions = [];
    const lines = [];
    for (const item of (items || [])) {
      if (!item || item.kind !== "uniform") continue;
      if (ctx.custom.get(item.name) !== item) continue;
      ctx.currentName = item.name;
      ctx.inline.clear(); // Keep fallback diagnostics scoped to each consuming uniform.
      const value = item.ast ? glslNode(item.ast, ctx) : {code: zeroGlsl(item.type), type: item.type};
      const code = normType(item.type) + "(" + glslCast(value.code, value.type, item.type) + ")";
      const line = "#define " + item.name + " (" + code + ")";
      lines.push(line);
      definitions.push({name: item.name, type: item.type, source: item.source, glsl: line});
    }
    const unsupportedList = ctx.unsupported.filter(e => definitions.some(d => d.name === e.name));
    const fallbacks = {};
    for (const u of unsupportedList) fallbacks[u.name] = u.fallback;
    return {glsl: lines.length ? lines.join("\n") + "\n" : "", definitions, unsupported: unsupportedList, fallbacks};
  }

// ---- JS evaluation ------------------------------------------------------------------------
  function isArrayLike(value) {
    return Array.isArray(value) || (value && typeof value.length === "number" && typeof value !== "string");
  }
  function convertValue(value, type) {
    const t = normType(type);
    const n = vecSize(t), d = matDim(t);
    if (t === "bool") {
      return Boolean(isArrayLike(value) ? value[0] : value);
    }
    if (t === "int" || t === "uint") {
      if (isArrayLike(value)) return value.length ? Math.trunc(value[0]) : 0;
      return Math.trunc(Number(value) || 0);
    }
    if (t === "float") {
      if (isArrayLike(value)) return value.length ? Number(value[0]) || 0 : 0;
      return Number(value) || 0;
    }
    if (n) {
      const out = [];
      if (isArrayLike(value)) {
        for (let i = 0; i < n; i++) {
          const x = i < value.length ? value[i] : (value.length ? value[value.length - 1] : 0);
          if (t[0] === "i" || t[0] === "u") out.push(Math.trunc(Number(x) || 0));
          else if (t[0] === "b") out.push(x ? 1 : 0);
          else out.push(Number(x) || 0);
        }
        return out;
      }
      const x = convertValue(value, compType(t));
      for (let i = 0; i < n; i++) out.push(x);
      return out;
    }
    if (d) {
      const out = new Float32Array(d * d);
      if (isArrayLike(value)) {
        if (value.length === 1) {
          const x = Number(value[0]) || 0;
          for (let i = 0; i < d; i++) out[i * d + i] = x;
        } else for (let i = 0; i < d * d; i++) out[i] = Number(value[i] || 0);
      } else {
        const x = Number(value) || 0;
        for (let i = 0; i < d; i++) out[i * d + i] = x;
      }
      return out;
    }
    return value;
  }

  function valueAt(v, i) {
    if (isArrayLike(v)) return v.length ? (i < v.length ? v[i] : v[v.length - 1]) : 0;
    return v;
  }
  function truthy(v) { return isArrayLike(v) ? v.some(x => !!x) : !!v; }
  function applyScalar(op, a, b) {
    switch (op) {
      case "+": return a + b;
      case "-": return a - b;
      case "*": return a * b;
      case "/": return b === 0 ? 0 : a / b;
      case "%": return b === 0 ? 0 : a % b;
      default: return 0;
    }
  }
  function applyArray(op, a, b, intMode) {
    const n = Math.max(a.length, b.length);
    const out = new Array(n);
    for (let i = 0; i < n; i++) {
      const x = valueAt(a, i), y = valueAt(b, i);
      if (op === "%") out[i] = y === 0 ? 0 : x % y;
      else if (op === "/" && intMode) out[i] = y === 0 ? 0 : Math.trunc(x / y);
      else out[i] = applyScalar(op, x, y);
    }
    return out;
  }
  function matMul(a, b, d) {
    const out = new Float32Array(d * d);
    for (let col = 0; col < d; col++) for (let row = 0; row < d; row++) {
      let sum = 0;
      for (let k = 0; k < d; k++) sum += a[k * d + row] * b[col * d + k];
      out[col * d + row] = sum;
    }
    return out;
  }
  function matVecMul(m, v, d) {
    const out = new Array(d);
    for (let row = 0; row < d; row++) {
      let sum = 0;
      for (let col = 0; col < d; col++) sum += m[col * d + row] * v[col];
      out[row] = sum;
    }
    return out;
  }
  function vecMatMul(v, m, d) {
    const out = new Array(d);
    for (let col = 0; col < d; col++) {
      let sum = 0;
      for (let row = 0; row < d; row++) sum += v[row] * m[col * d + row];
      out[col] = sum;
    }
    return out;
  }
  function map1(v, fn) { return isArrayLike(v) ? Array.from(v, x => fn(x)) : fn(v); }
  function map2(a, b, fn) {
    if (!isArrayLike(a) && !isArrayLike(b)) return fn(a, b);
    const n = Math.max(isArrayLike(a) ? a.length : 1, isArrayLike(b) ? b.length : 1);
    const out = new Array(n);
    for (let i = 0; i < n; i++) out[i] = fn(valueAt(a, i), valueAt(b, i));
    return out;
  }
  function mapN(args, fn) {
    let n = 1;
    for (const a of args) if (isArrayLike(a)) n = Math.max(n, a.length);
    if (n === 1) return fn.apply(null, args);
    const out = new Array(n);
    for (let i = 0; i < n; i++) out[i] = fn.apply(null, args.map(a => valueAt(a, i)));
    return out;
  }
  function constructVec(args, n, mode) {
    const flat = [];
    for (const a of args) {
      if (isArrayLike(a)) for (const x of a) flat.push(x);
      else flat.push(a);
    }
    const out = new Array(n);
    if (flat.length === 1) for (let i = 0; i < n; i++) out[i] = flat[0];
    else for (let i = 0; i < n; i++) out[i] = i < flat.length ? flat[i] : 0;
    return out.map(x => mode === "int" ? Math.trunc(Number(x) || 0) : mode === "bool" ? (x ? 1 : 0) : Number(x) || 0);
  }
  function constructMat(args, d) {
    const out = new Float32Array(d * d);
    if (args.length === 1) {
      const v = args[0];
      if (!isArrayLike(v)) {
        for (let i = 0; i < d; i++) out[i * d + i] = Number(v) || 0;
        return out;
      }
      const sd = v.length === 16 ? 4 : v.length === 9 ? 3 : v.length === 4 ? 2 : 0;
      if (sd > 0) {
        for (let i = 0; i < d; i++) out[i * d + i] = 1;
        const m = Math.min(sd, d);
        for (let col = 0; col < m; col++) for (let row = 0; row < m; row++) out[col * d + row] = v[col * sd + row];
        return out;
      }
    }
    const flat = [];
    for (const a of args) {
      if (isArrayLike(a)) for (const x of a) flat.push(x);
      else flat.push(a);
    }
    for (let i = 0; i < d * d; i++) out[i] = Number(flat[i] || 0);
    return out;
  }
  function transposeMat(m, d) {
    const out = new Float32Array(d * d);
    for (let col = 0; col < d; col++) for (let row = 0; row < d; row++) out[col * d + row] = m[row * d + col];
    return out;
  }
  function determinantMat(m, d) {
    if (d === 2) return m[0] * m[3] - m[2] * m[1];
    if (d === 3) {
      const a = m[0], b = m[3], c = m[6], dd = m[1], e = m[4], f = m[7], g = m[2], h = m[5], i = m[8];
      return a * (e * i - f * h) - b * (dd * i - f * g) + c * (dd * h - e * g);
    }
    const s0 = m[0] * m[5] - m[4] * m[1], s1 = m[0] * m[6] - m[4] * m[2], s2 = m[0] * m[7] - m[4] * m[3];
    const s3 = m[1] * m[6] - m[5] * m[2], s4 = m[1] * m[7] - m[5] * m[3], s5 = m[2] * m[7] - m[6] * m[3];
    const c5 = m[10] * m[15] - m[14] * m[11], c4 = m[9] * m[15] - m[13] * m[11], c3 = m[9] * m[14] - m[13] * m[10];
    const c2 = m[8] * m[15] - m[12] * m[11], c1 = m[8] * m[14] - m[12] * m[10], c0 = m[8] * m[13] - m[12] * m[9];
    return s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
  }
  function inverseMat(m, d) {
    if (d === 2) {
      const det = m[0] * m[3] - m[2] * m[1];
      if (Math.abs(det) < 1e-12) return Float32Array.of(1, 0, 0, 1);
      const inv = 1 / det;
      return Float32Array.of(m[3] * inv, -m[1] * inv, -m[2] * inv, m[0] * inv);
    }
    if (d === 3) {
      const a = m[0], b = m[3], c = m[6], dd = m[1], e = m[4], f = m[7], g = m[2], h = m[5], i = m[8];
      const c00 = e * i - f * h, c01 = -(dd * i - f * g), c02 = dd * h - e * g;
      const c10 = -(b * i - c * h), c11 = a * i - c * g, c12 = -(a * h - b * g);
      const c20 = b * f - c * e, c21 = -(a * f - c * dd), c22 = a * e - b * dd;
      const det = a * c00 + b * c01 + c * c02;
      if (Math.abs(det) < 1e-12) return constructMat([1], 3);
      const inv = 1 / det;
      return Float32Array.of(c00 * inv, c01 * inv, c02 * inv, c10 * inv, c11 * inv, c12 * inv, c20 * inv, c21 * inv, c22 * inv);
    }
    const s0 = m[0] * m[5] - m[4] * m[1], s1 = m[0] * m[6] - m[4] * m[2], s2 = m[0] * m[7] - m[4] * m[3];
    const s3 = m[1] * m[6] - m[5] * m[2], s4 = m[1] * m[7] - m[5] * m[3], s5 = m[2] * m[7] - m[6] * m[3];
    const c5 = m[10] * m[15] - m[14] * m[11], c4 = m[9] * m[15] - m[13] * m[11], c3 = m[9] * m[14] - m[13] * m[10];
    const c2 = m[8] * m[15] - m[12] * m[11], c1 = m[8] * m[14] - m[12] * m[10], c0 = m[8] * m[13] - m[12] * m[9];
    const det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
    if (Math.abs(det) < 1e-12) return constructMat([1], 4);
    const inv = 1 / det;
    const out = new Float32Array(16);
    out[0] = (m[5] * c5 - m[6] * c4 + m[7] * c3) * inv;
    out[1] = (-m[1] * c5 + m[2] * c4 - m[3] * c3) * inv;
    out[2] = (m[13] * s5 - m[14] * s4 + m[15] * s3) * inv;
    out[3] = (-m[9] * s5 + m[10] * s4 - m[11] * s3) * inv;
    out[4] = (-m[4] * c5 + m[6] * c2 - m[7] * c1) * inv;
    out[5] = (m[0] * c5 - m[2] * c2 + m[3] * c1) * inv;
    out[6] = (-m[12] * s5 + m[14] * s2 - m[15] * s1) * inv;
    out[7] = (m[8] * s5 - m[10] * s2 + m[11] * s1) * inv;
    out[8] = (m[4] * c4 - m[5] * c2 + m[7] * c0) * inv;
    out[9] = (-m[0] * c4 + m[1] * c2 - m[3] * c0) * inv;
    out[10] = (m[12] * s4 - m[13] * s2 + m[15] * s0) * inv;
    out[11] = (-m[8] * s4 + m[9] * s2 - m[11] * s0) * inv;
    out[12] = (-m[4] * c3 + m[5] * c1 - m[6] * c0) * inv;
    out[13] = (m[0] * c3 - m[1] * c1 + m[2] * c0) * inv;
    out[14] = (-m[12] * s3 + m[13] * s1 - m[14] * s0) * inv;
    out[15] = (m[8] * s3 - m[9] * s1 + m[10] * s0) * inv;
    return out;
  }

  function compileJs(items, options) {
    const opts = options || {};
    const list = Array.isArray(items) ? items : [];
    const byName = new Map();
    for (const item of list) if (item && item.name) byName.set(item.name, item);
    const ctx = makeContext(list, opts);
    const deps = new Map();
    for (const item of byName.values()) {
      const refs = collectRefs(item.ast);
      deps.set(item.name, [...refs].filter(name => byName.has(name) && name !== item.name));
    }
    const order = [], visited = new Set(), visiting = new Set();
    const visit = name => {
      if (visited.has(name)) return;
      if (visiting.has(name)) return;
      visiting.add(name);
      for (const dep of deps.get(name) || []) visit(dep);
      visiting.delete(name);
      visited.add(name);
      order.push(name);
    };
    for (const name of byName.keys()) visit(name);

    const state = {
      smooth: new Map(),
      frame: 0,
      frameTime: opts.frameTime !== undefined ? Number(opts.frameTime) : 1 / 60,
      random: typeof opts.random === "function" ? opts.random : Math.random,
      lastTime: undefined,
      _dt: 1 / 60,
      reset() {
        this.smooth.clear();
        this.frame = 0;
        this.lastTime = undefined;
        this._dt = 1 / 60;
      },
    };
    const cache = new Map();
    let frameEnv;

    const typeOf = node => inferNode(node, ctx);
    const ev = node => convertValue(evalRaw(node), typeOf(node));

    function evalRaw(node) {
      if (!node) return 0;
      switch (node.k) {
        case "num": return node.v;
        case "var": {
          if (cache.has(node.name)) return cache.get(node.name);
          if (Object.prototype.hasOwnProperty.call(frameEnv, node.name)) return frameEnv[node.name];
          return 0;
        }
        case "un": {
          const x = ev(node.x);
          if (node.op === "!") return truthy(x) ? 0 : 1;
          if (node.op === "~") return ~(Math.trunc(valueAt(x, 0)) | 0);
          if (node.op === "-") return map1(x, v => -v);
          return x;
        }
        case "bin": return evalBinary(node);
        case "cond": return truthy(ev(node.c)) ? ev(node.a) : ev(node.b);
        case "call": return evalCall(node);
        case "mat": {
          const x = ev(node.x), t = typeOf(node.x);
          let dim = matDim(t);
          if (!dim) dim = isArrayLike(x) ? (x.length === 16 ? 4 : x.length === 9 ? 3 : x.length === 4 ? 2 : 4) : 4;
          return Number(valueAt(x, node.col * dim + node.row)) || 0;
        }
        case "idx": {
          const x = ev(node.x), i = Math.trunc(Number(ev(node.i)) || 0);
          const dim = matDim(typeOf(node.x));
          if (dim) {
            const out = [];
            for (let row = 0; row < dim; row++) out.push(Number(valueAt(x, i * dim + row)) || 0);
            return out;
          }
          return valueAt(x, i);
        }
        case "swiz": {
          const x = ev(node.x);
          const comps = String(node.comps || "x").replace(/[^xyzwrgbastpq]/g, "") || "x";
          const map = {x: 0, y: 1, z: 2, w: 3, r: 0, g: 1, b: 2, a: 3, s: 0, t: 1, p: 2, q: 3};
          const out = [];
          for (const c of comps) out.push(Number(valueAt(x, map[c] || 0)) || 0);
          return out.length === 1 ? out[0] : out;
        }
        default: return 0;
      }
    }

    function evalBinary(node) {
      const op = node.op;
      if (op === "&&") return truthy(ev(node.a)) && truthy(ev(node.b)) ? 1 : 0;
      if (op === "||") return truthy(ev(node.a)) || truthy(ev(node.b)) ? 1 : 0;
      const ta = typeOf(node.a), tb = typeOf(node.b);
      const a = ev(node.a), b = ev(node.b);
      if (["==", "!=", "<", ">", "<=", ">="].includes(op)) {
        const x = isArrayLike(a) ? a : [a], y = isArrayLike(b) ? b : [b];
        const n = Math.max(x.length, y.length);
        const cmp = (l, r) => {
          switch (op) {
            case "==": return l === r;
            case "!=": return l !== r;
            case "<": return l < r;
            case ">": return l > r;
            case "<=": return l <= r;
            default: return l >= r;
          }
        };
        if (op === "==" || op === "!=") {
          let all = true;
          for (let i = 0; i < n; i++) all = all && cmp(valueAt(x, i), valueAt(y, i));
          return op === "==" ? (all ? 1 : 0) : (all ? 0 : 1);
        }
        return cmp(valueAt(x, 0), valueAt(y, 0)) ? 1 : 0;
      }
      if (["^", "&", "|", "<<", ">>"].includes(op)) {
        const x = isArrayLike(a) ? a : [a], y = isArrayLike(b) ? b : [b];
        const n = Math.max(x.length, y.length), out = new Array(n);
        for (let i = 0; i < n; i++) {
          const l = Math.trunc(valueAt(x, i)) | 0, r = Math.trunc(valueAt(y, i)) | 0;
          out[i] = op === "^" ? (l ^ r) : op === "&" ? (l & r) : op === "|" ? (l | r) : op === "<<" ? (l << r) : (l >> r);
        }
        return out;
      }
      const am = matDim(ta), bm = matDim(tb), av = vecSize(ta), bv = vecSize(tb);
      if (op === "*") {
        if (am && bm) return matMul(a, b, am);
        if (am && bv) return matVecMul(a, b, am);
        if (av && bm) return vecMatMul(a, b, bm);
        if (am) return map1(a, x => map1(b, y => x * y));
        if (bm) return map1(b, y => map1(a, x => x * y));
      }
      if (am || bm) {
        if ((op === "+" || op === "-" || op === "/") && am === bm) {
          const n = Math.max(a.length, b.length), out = new Array(n);
          for (let i = 0; i < n; i++) out[i] = applyScalar(op, valueAt(a, i), valueAt(b, i));
          return out;
        }
      }
      if (op === "%") {
        const result = typeOf(node);
        const intMode = result === "int" || (vecSize(result) && compType(result) === "int");
        if (isArrayLike(a) || isArrayLike(b)) return applyArray(op, isArrayLike(a) ? a : [a], isArrayLike(b) ? b : [b], intMode);
        if (intMode) return b === 0 ? 0 : a % b;
        return applyScalar(op, a, b);
      }
      if (isArrayLike(a) || isArrayLike(b)) return applyArray(op, isArrayLike(a) ? a : [a], isArrayLike(b) ? b : [b], false);
      return applyScalar(op, a, b);
    }

    function evalCall(node) {
      const name = node.name.toLowerCase();
      const args = node.args;
      const type = typeOf(node);
      if (CONSTRUCTORS.has(name)) {
        if (name === "float") return Number(ev(args[0])) || 0;
        if (name === "int") return Math.trunc(Number(ev(args[0])) || 0);
        if (name === "bool") return truthy(ev(args[0])) ? 1 : 0;
        const values = args.map(a => ev(a));
        const n = vecSize(name);
        if (n) return constructVec(values, n, name[0] === "i" || name[0] === "u" ? "int" : name[0] === "b" ? "bool" : "float");
        const d = matDim(name);
        if (d) return constructMat(values, d);
        return 0;
      }
      if (name === "if") {
        for (let i = 0; i + 1 < args.length; i += 2) if (truthy(ev(args[i]))) return ev(args[i + 1]);
        return args.length % 2 === 1 ? ev(args[args.length - 1]) : 0;
      }
      if (name === "smooth") {
        // Iris accepts legacy IDs, but maintains a separate accumulator per call site.
        const offset = smoothTarget(args);
        const target = ev(args[offset]);
        const up = args[offset + 1] ? ev(args[offset + 1]) : 1;
        const down = args[offset + 2] ? ev(args[offset + 2]) : up;
        const current = state.smooth.get(node);
        const dt = state._dt > 0 ? state._dt : 1 / 60;
        const n = isArrayLike(target) ? target.length : 1;
        if (!current || current.length !== n) {
          const fresh = Array.from({length: n}, (_, i) => valueAt(target, i));
          state.smooth.set(node, fresh);
          return fresh.length === 1 ? fresh[0] : fresh;
        }
        const out = new Array(n);
        for (let i = 0; i < n; i++) {
          const t = valueAt(target, i), s = valueAt(current, i);
          const fade = t > s ? valueAt(up, i) : valueAt(down, i);
          // Match Iris SmoothFloat: half-life is 0.1 * fade seconds.
          const k = fade <= 0 ? 1 : 1 - Math.pow(0.5, dt / (0.1 * fade));
          out[i] = s + (t - s) * k;
        }
        state.smooth.set(node, out);
        return out.length === 1 ? out[0] : out;
      }
      if (name === "random") {
        if (args.length !== 2) return state.random();
        const lo = ev(args[0]), hi = ev(args[1]);
        return lo + state.random() * (hi - lo);
      }
      if (name === "randomint") {
        let lo = -2147483648, hi = 2147483648;
        if (args.length === 1) { lo = 0; hi = Math.trunc(ev(args[0])); }
        else if (args.length === 2) { lo = Math.trunc(ev(args[0])); hi = Math.trunc(ev(args[1])); }
        return hi > lo ? lo + Math.floor(state.random() * (hi - lo)) : 0;
      }
      if (name === "log" && args.length === 2) return Math.log(ev(args[1])) / Math.log(ev(args[0]));
      if (name === "between" || name === "equals" || name === "in") {
        const a = ev(args[0]);
        if (name === "between") return a >= ev(args[1]) && a <= ev(args[2]);
        if (name === "equals") return Math.abs(a - ev(args[1])) <= ev(args[2]);
        // Registry IDs can legitimately be zero. A missing biome or BIOME_* constant
        // must not compare equal to the evaluator's generic zero fallback.
        const fromFrame = node => node?.k === "var" && !cache.has(node.name);
        const hasId = node => Number.isInteger(frameEnv[node.name]);
        if (args[0]?.name === "biome" && fromFrame(args[0]) && !hasId(args[0])) return false;
        return args.slice(1).some(x =>
          !(fromFrame(x) && x.name.startsWith("BIOME_") && !hasId(x)) && a === ev(x));
      }
      if (name === "defined") return truthy(ev(args[0])) ? 1 : 0;
      if (name === "fmod" || name === "mod") {
        const a = ev(args[0]), b = ev(args[1]);
        return map2(a, b, (x, y) => y === 0 ? 0 : x - y * Math.floor(x / y));
      }
      if (name === "atan2" || (name === "atan" && args.length > 1)) {
        return map2(ev(args[0]), ev(args[1]), (y, x) => Math.atan2(y, x));
      }
      if (name === "lerp" || name === "mix") return mapN([ev(args[0]), ev(args[1]), ev(args[2])], (a, b, t) => a + (b - a) * t);
      if (name === "min" || name === "max" || name === "clamp") {
        const values = args.map(a => ev(a));
        const fn = name === "min" ? Math.min : name === "max" ? Math.max : (x, lo, hi) => Math.max(lo, Math.min(hi, x));
        return mapN(values, fn);
      }
      if (name === "step" || name === "edge") return map2(ev(args[0]), ev(args[1]), (edge, x) => x < edge ? 0 : 1);
      if (name === "smoothstep") return mapN([ev(args[0]), ev(args[1]), ev(args[2])], (e0, e1, x) => {
        if (e0 === e1) return x < e0 ? 0 : 1;
        const t = Math.max(0, Math.min(1, (x - e0) / (e1 - e0)));
        return t * t * (3 - 2 * t);
      });
      if (name === "fract") return map1(ev(args[0]), x => x - Math.floor(x));
      if (name === "frac") return map1(ev(args[0]), x => x - Math.floor(x));
      if (name === "radians" || name === "torad") return map1(ev(args[0]), x => x * Math.PI / 180);
      if (name === "degrees" || name === "todeg") return map1(ev(args[0]), x => x * 180 / Math.PI);
      if (name === "exp10") return map1(ev(args[0]), x => Math.pow(10, x));
      if (name === "log10") return map1(ev(args[0]), x => Math.log10 ? Math.log10(x) : Math.log(x) / Math.LN10);
      if (name === "hypot") return map2(ev(args[0]), ev(args[1]), (a, b) => Math.hypot(a, b));
      if (name === "saturate") return map1(ev(args[0]), x => Math.max(0, Math.min(1, x)));
      if (name === "length") {
        const v = ev(args[0]);
        let sum = 0;
        for (const x of (isArrayLike(v) ? v : [v])) sum += x * x;
        return Math.sqrt(sum);
      }
      if (name === "distance" || name === "dot") {
        const a = ev(args[0]), b = ev(args[1]);
        const n = Math.max(isArrayLike(a) ? a.length : 1, isArrayLike(b) ? b.length : 1);
        let sum = 0;
        for (let i = 0; i < n; i++) {
          const x = valueAt(a, i), y = valueAt(b, i);
          sum += name === "dot" ? x * y : (x - y) * (x - y);
        }
        return name === "dot" ? sum : Math.sqrt(sum);
      }
      if (name === "cross") {
        const a = ev(args[0]), b = ev(args[1]);
        const ax = valueAt(a, 0), ay = valueAt(a, 1), az = valueAt(a, 2);
        const bx = valueAt(b, 0), by = valueAt(b, 1), bz = valueAt(b, 2);
        return [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
      }
      if (name === "normalize") {
        const v = ev(args[0]);
        let sum = 0;
        for (const x of (isArrayLike(v) ? v : [v])) sum += x * x;
        const inv = sum > 0 ? 1 / Math.sqrt(sum) : 0;
        return map1(v, x => x * inv);
      }
      if (name === "reflect") {
        const inc = ev(args[0]), norm = ev(args[1]);
        let d = 0;
        const n = Math.max(isArrayLike(inc) ? inc.length : 1, isArrayLike(norm) ? norm.length : 1);
        for (let i = 0; i < n; i++) d += valueAt(norm, i) * valueAt(inc, i);
        return map2(inc, norm, (x, y) => x - 2 * d * y);
      }
      if (name === "transpose" || name === "inverse" || name === "determinant") {
        const m = ev(args[0]), d = matDim(typeOf(args[0])) || (isArrayLike(m) && m.length === 16 ? 4 : isArrayLike(m) && m.length === 9 ? 3 : 2);
        if (name === "transpose") return transposeMat(m, d);
        if (name === "inverse") return inverseMat(m, d);
        return determinantMat(m, d);
      }
      const unary = {
        sin: Math.sin, cos: Math.cos, tan: Math.tan, asin: Math.asin, acos: Math.acos,
        atan: Math.atan, sinh: Math.sinh, cosh: Math.cosh, tanh: Math.tanh,
        exp: Math.exp, exp2: x => Math.pow(2, x), log: Math.log, log2: Math.log2 || (x => Math.log(x) / Math.LN2),
        sqrt: Math.sqrt, inversesqrt: x => x > 0 ? 1 / Math.sqrt(x) : 0,
        floor: Math.floor, ceil: Math.ceil, round: Math.round,
        trunc: Math.trunc, abs: Math.abs, sign: Math.sign, fract: x => x - Math.floor(x),
      };
      if (unary[name]) return map1(ev(args[0]), unary[name]);
      if (name === "pow") return map2(ev(args[0]), ev(args[1]), (a, b) => Math.pow(a, b));
      return convertValue(0, type);
    }

    function evaluate(env) {
      env = env || {};
      frameEnv = env;
      state.frame++;
      let dt;
      if (env.frameTime !== undefined && Number(env.frameTime) > 0) dt = Number(env.frameTime);
      else if (env.dt !== undefined && Number(env.dt) > 0) dt = Number(env.dt);
      else if (env.time !== undefined && state.lastTime !== undefined) dt = Number(env.time) - state.lastTime;
      if (!(dt > 0)) dt = state.frameTime > 0 ? state.frameTime : 1 / 60;
      if (env.time !== undefined) state.lastTime = Number(env.time);
      state._dt = dt;
      cache.clear();
      const out = new Map();
      for (const name of order) {
        const item = byName.get(name);
        let value = 0;
        try {
          value = item.ast ? ev(item.ast) : 0;
        } catch (e) {
          value = 0;
        }
        const converted = convertValue(value, item.type);
        cache.set(name, converted);
        out.set(name, converted);
      }
      frameEnv = undefined;
      return Object.fromEntries(out);
    }

    evaluate.state = state;
    evaluate.order = order;
    evaluate.items = byName;
    evaluate.types = Object.fromEntries([...byName.values()].map(item => [item.name, item.type]));
    evaluate.dependencies = deps;
    return evaluate;
  }

  return {
    VERSION, BUILTIN_TYPES,
    parseExpression, collectRefs,
    parseProperties, preprocessProperties,
    toGlsl, compileJs,
    typeLength,
  };
});
