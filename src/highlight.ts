export type TokenKind =
  | "plain"
  | "comment"
  | "string"
  | "number"
  | "keyword"
  | "type"
  | "function"
  | "variable"
  | "property"
  | "tag"
  | "attr"
  | "meta"
  | "operator"
  | "inserted"
  | "deleted";

export interface CodeToken {
  text: string;
  kind: TokenKind;
}

interface StringSpec {
  open: string;
  close: string;
  multiline?: boolean;
}

interface LangConfig {
  keywords?: string;
  types?: string;
  lineComments?: string[];
  blockComments?: [string, string][];
  strings?: StringSpec[];
  caseInsensitive?: boolean;
  variablePattern?: string;
  decorator?: boolean;
  preprocessor?: boolean;
  jsonProperty?: boolean;
  cssProperty?: boolean;
  keyValue?: boolean;
  sections?: boolean;
  colorHex?: boolean;
  metaPattern?: string;
}

interface ParsedConfig extends LangConfig {
  keywordSet: Set<string>;
  typeSet: Set<string>;
  pattern: string;
}

const words = (source: string) => source.split(/\s+/).filter(Boolean);
const escapeRe = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

const QUOTES: StringSpec[] = [
  { open: '"', close: '"' },
  { open: "'", close: "'" },
];

const JS_KEYWORDS =
  "async await break case catch class const continue debugger default delete do else enum export extends false finally for from function get if implements import in instanceof interface let new null of package private protected public readonly return set static super switch this throw true try type typeof undefined var void while with yield as declare keyof namespace abstract";
const JS_TYPES =
  "any unknown never string number boolean object symbol bigint Array ReadonlyArray Promise Record Partial Pick Omit Map Set WeakMap WeakSet Date RegExp Error Function Object String Number Boolean BigInt JSON Math console window document globalThis React useState useEffect useMemo useRef useCallback";

const LANGUAGE_CONFIGS: Record<string, LangConfig> = {
  shell: {
    keywords:
      "if then else elif fi for in do done while until case esac function return exit local export readonly unset source eval exec trap set shift break continue select time",
    types:
      "echo printf read cd pwd test grep egrep sed awk curl wget jq mkdir rmdir rm cp mv cat head tail find xargs sort uniq tr cut wc date basename dirname realpath mktemp chmod chown ln touch python python3 node npm pnpm yarn git docker cargo rustc go java mvn gradle tar gzip unzip sleep kill ps true false",
    lineComments: ["#"],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
      { open: "`", close: "`", multiline: true },
    ],
    variablePattern: "\\$(?:\\{[^}\\n]+\\}|[A-Za-z_][A-Za-z0-9_]*|[0-9@#?$!*-])",
    keyValue: true,
  },
  powershell: {
    keywords:
      "begin break catch class continue data define do dynamicparam else elseif end enum exit filter finally for foreach from function hidden if in inlinescript parallel param process return sequence switch throw trap try until using var while workflow",
    types:
      "Get-ChildItem Get-Content Set-Content Get-Item Test-Path New-Item Remove-Item Copy-Item Move-Item Select-Object Where-Object ForEach-Object Sort-Object Measure-Object Write-Host Write-Output Write-Error Out-File Join-Path Split-Path Resolve-Path Test-Connection Invoke-WebRequest Invoke-RestMethod Start-Process Stop-Process Get-Process",
    lineComments: ["#"],
    blockComments: [["<#", "#>"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
    ],
    variablePattern: "\\$(?:\\{[^}\\n]+\\}|[A-Za-z_][\\w:]*)",
  },
  batch: {
    keywords:
      "echo set if else for in do goto call exit cd chdir copy move del erase mkdir md rmdir rd dir type find findstr start pause rem shift setlocal endlocal enabledelayedexpansion disabledelayedexpansion pushd popd title color cls",
    lineComments: ["::"],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
    ],
    variablePattern: "%[A-Za-z_][\\w]*%|![A-Za-z_][\\w]*!",
    caseInsensitive: true,
  },
  python: {
    keywords:
      "and as assert async await break class continue def del elif else except finally for from global if import in is lambda match case nonlocal not or pass raise return try while with yield True False None",
    types:
      "int float complex str bytes bytearray bool list tuple dict set frozenset range len print open type isinstance issubclass enumerate zip map filter sorted reversed sum min max abs round any all input super object property classmethod staticmethod Exception BaseException ValueError TypeError KeyError IndexError RuntimeError OSError FileNotFoundError StopIteration",
    lineComments: ["#"],
    strings: [
      { open: '"""', close: '"""', multiline: true },
      { open: "'''", close: "'''", multiline: true },
      ...QUOTES,
    ],
    decorator: true,
  },
  javascript: {
    keywords: JS_KEYWORDS,
    types: JS_TYPES,
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
      { open: "`", close: "`", multiline: true },
    ],
  },
  typescript: {
    keywords: JS_KEYWORDS,
    types: JS_TYPES,
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
      { open: "`", close: "`", multiline: true },
    ],
  },
  rust: {
    keywords:
      "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while",
    types:
      "String str bool char u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64 Vec Option Result Box Some None Ok Err Rc Arc HashMap HashSet BTreeMap BTreeSet",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
    ],
  },
  go: {
    keywords:
      "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var true false nil iota",
    types:
      "bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint16 uint32 uint64 uintptr any",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
      { open: "`", close: "`", multiline: true },
    ],
  },
  java: {
    keywords:
      "abstract assert break case catch class const continue default do else enum extends final finally for goto if implements import instanceof interface native new package private protected public return static strictfp super switch synchronized this throw throws transient try volatile while true false null var record sealed permits",
    types:
      "boolean byte char double float int long short void String Object List Map Set ArrayList HashMap HashSet Optional Integer Long Double Boolean Character",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
    ],
    decorator: true,
  },
  kotlin: {
    keywords:
      "as break class continue do else false for fun if in interface is null object package return super this throw true try typealias typeof val var when while by catch constructor delegate dynamic field file finally get import init param property receiver set setparam where actual abstract annotation companion const crossinline data enum expect external final infix inline inner internal lateinit noinline open operator out override private protected public reified sealed suspend tailrec vararg",
    types:
      "Any Boolean Byte Char Double Float Int Long Short String Unit Nothing List Map Set MutableList MutableMap ArrayList HashMap",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"""', close: '"""', multiline: true },
      ...QUOTES,
    ],
    decorator: true,
  },
  csharp: {
    keywords:
      "abstract as async await base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach goto if implicit in int interface internal is lock long namespace new null object operator out override params private protected public readonly ref return sbyte sealed short sizeof stackalloc static string struct switch this throw true try typeof uint ulong unchecked unsafe ushort using var virtual void volatile while record init required",
    types:
      "String Object Int32 Int64 Double Boolean Char Decimal Byte Task List Dictionary HashSet IEnumerable",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
    ],
    preprocessor: true,
  },
  c: {
    keywords:
      "auto break case const continue default do else enum extern for goto if inline register restrict return sizeof static struct switch typedef union volatile while _Bool",
    types:
      "void char short int long float double signed unsigned size_t ssize_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t bool FILE",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: QUOTES,
    preprocessor: true,
  },
  cpp: {
    keywords:
      "alignas alignof and asm auto break case catch class concept const consteval constexpr constinit const_cast continue co_await co_return co_yield decltype default delete do dynamic_cast else enum explicit export extern false final for friend goto if inline mutable namespace new noexcept nullptr operator override private protected public register reinterpret_cast requires return sizeof static static_assert static_cast struct switch template this thread_local throw true try typedef typeid typename union using virtual volatile while",
    types:
      "void char short int long float double signed unsigned bool size_t wchar_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t string string_view vector map unordered_map set unordered_set array optional unique_ptr shared_ptr",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: QUOTES,
    preprocessor: true,
  },
  swift: {
    keywords:
      "associatedtype class deinit enum extension fileprivate func import init inout internal let open operator private precedencegroup protocol public rethrows static struct subscript typealias var break case continue default defer do else fallthrough for guard if in repeat return throw switch where while as catch false is nil super self Self throw throws true try",
    types:
      "String Int Double Float Bool Character Array Dictionary Set Optional Result Error Void Any",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"""', close: '"""', multiline: true },
      ...QUOTES,
    ],
    decorator: true,
  },
  dart: {
    keywords:
      "abstract as assert async await break case catch class const continue covariant default deferred do dynamic else enum export extends extension external factory false final finally for Function get hide if implements import in interface is late library mixin new null on operator part required rethrow return set show static super switch sync this throw true try typedef var void while with yield",
    types: "String int double bool num List Map Set Future Stream Object dynamic",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: '"""', close: '"""', multiline: true },
      { open: "'''", close: "'''", multiline: true },
      ...QUOTES,
    ],
    decorator: true,
  },
  ruby: {
    keywords:
      "alias and begin break case class def defined do else elsif end ensure false for if in module next nil not or redo rescue retry return self super then true undef unless until when while yield require require_relative attr_accessor attr_reader attr_writer include extend",
    types:
      "String Integer Float Hash Array Symbol Range Regexp Time File Proc",
    lineComments: ["#"],
    blockComments: [["=begin", "=end"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
      { open: "`", close: "`", multiline: true },
    ],
    variablePattern: "@@?[A-Za-z_][\\w]*|\\$[A-Za-z_][\\w]*",
  },
  php: {
    keywords:
      "abstract and array as break callable case catch class clone const continue declare default do echo else elseif empty enddeclare endfor endforeach endif endswitch endwhile eval exit extends final finally fn for foreach function global goto if implements include include_once instanceof insteadof interface isset list match namespace new or print private protected public readonly require require_once return static switch throw trait try unset use var while xor yield true false null",
    types:
      "int float string bool array object mixed void iterable callable self parent static Exception Error Throwable PDO",
    lineComments: ["//", "#"],
    blockComments: [["/*", "*/"]],
    strings: QUOTES,
    variablePattern: "\\$[A-Za-z_][\\w]*",
  },
  lua: {
    keywords:
      "and break do else elseif end false for function goto if in local nil not or repeat return then true until while",
    types:
      "string number boolean table function nil thread userdata print pairs ipairs pcall require setmetatable getmetatable type tostring tonumber io os math string table coroutine",
    lineComments: ["--"],
    blockComments: [["--[[", "]]"]],
    strings: [
      { open: '"', close: '"' },
      { open: "'", close: "'" },
      { open: "[[", close: "]]", multiline: true },
    ],
  },
  sql: {
    keywords:
      "select from where insert into values update set delete create table alter drop index view join left right inner outer full on as and or not null is in like ilike between group by order having limit offset distinct union all case when then else end exists primary key foreign references default unique check constraint asc desc if replace returning with recursive window over partition",
    types:
      "int integer bigint smallint tinyint decimal numeric float double real char varchar text date time timestamp datetime boolean bool json jsonb uuid serial bigserial blob",
    lineComments: ["--"],
    blockComments: [["/*", "*/"]],
    strings: [
      { open: "'", close: "'" },
      { open: '"', close: '"' },
      { open: "`", close: "`" },
    ],
    caseInsensitive: true,
  },
  json: {
    keywords: "true false null",
    strings: [{ open: '"', close: '"' }],
    jsonProperty: true,
  },
  jsonc: {
    keywords: "true false null",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: [{ open: '"', close: '"' }],
    jsonProperty: true,
  },
  yaml: {
    keywords: "true false null yes no on off",
    lineComments: ["#"],
    strings: QUOTES,
    keyValue: true,
    variablePattern: "[&*][A-Za-z_][\\w.-]*",
  },
  toml: {
    keywords: "true false",
    lineComments: ["#"],
    strings: [
      { open: '"""', close: '"""', multiline: true },
      { open: "'''", close: "'''", multiline: true },
      ...QUOTES,
    ],
    keyValue: true,
    sections: true,
  },
  ini: {
    keywords: "true false null yes no on off",
    lineComments: ["#", ";"],
    strings: QUOTES,
    keyValue: true,
    sections: true,
  },
  dockerfile: {
    keywords:
      "FROM RUN CMD LABEL MAINTAINER EXPOSE ENV ADD COPY ENTRYPOINT VOLUME USER WORKDIR ARG ONBUILD STOPSIGNAL HEALTHCHECK SHELL AS",
    lineComments: ["#"],
    strings: QUOTES,
    variablePattern: "\\$(?:\\{[^}\\n]+\\}|[A-Za-z_][\\w]*)",
    caseInsensitive: true,
  },
  makefile: {
    keywords:
      "include define endef ifdef ifndef ifeq ifneq else endif export unexport override private vpath",
    lineComments: ["#"],
    strings: QUOTES,
    variablePattern: "\\$[({][^)}\\n]+[)}]|\\$[@<^?*+]",
  },
  css: {
    keywords:
      "important inherit initial unset revert none auto block inline flex grid absolute relative fixed sticky hidden visible transparent currentColor",
    blockComments: [["/*", "*/"]],
    strings: QUOTES,
    cssProperty: true,
    colorHex: true,
    metaPattern: "@[A-Za-z-]+",
  },
  scss: {
    keywords:
      "important inherit initial unset revert none auto block inline flex grid absolute relative fixed sticky hidden visible transparent currentColor",
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: QUOTES,
    cssProperty: true,
    colorHex: true,
    metaPattern: "@[A-Za-z-]+|\\$[A-Za-z_][\\w-]*",
    variablePattern: "\\$[A-Za-z_][\\w-]*",
  },
  diff: {},
  html: {},
  xml: {},
};

function stringPattern(spec: StringSpec): string {
  const open = escapeRe(spec.open);
  const close = escapeRe(spec.close);
  if (spec.multiline) {
    return `${open}[\\s\\S]*?(?:${close}|(?![\\s\\S]))`;
  }
  const quote = spec.open[0];
  return `${open}(?:\\\\[^\\n]|[^\\\\\\n${quote}])*(?:${close}|(?=\\n|(?![\\s\\S])))`;
}

function buildPattern(config: LangConfig): string {
  const parts: string[] = [];
  const comments: string[] = [];
  for (const [open, close] of config.blockComments ?? []) {
    comments.push(`${escapeRe(open)}[\\s\\S]*?(?:${escapeRe(close)}|(?![\\s\\S]))`);
  }
  for (const line of config.lineComments ?? []) {
    comments.push(`${escapeRe(line)}[^\\n]*`);
  }
  if (comments.length) parts.push(`(?<comment>${comments.join("|")})`);
  const metas: string[] = [];
  if (config.preprocessor) metas.push("^[ \\t]*#[ \\t]*[A-Za-z_][^\\n]*");
  if (config.metaPattern) metas.push(config.metaPattern);
  if (metas.length) parts.push(`(?<meta>${metas.join("|")})`);
  if (config.decorator) parts.push("(?<decorator>@[A-Za-z_][\\w.]*)");
  if (config.jsonProperty) {
    parts.push('(?<property>"(?:\\\\.|[^"\\\\\\n])*"(?=[ \\t]*:))');
  }
  if (config.cssProperty) {
    parts.push("(?<property>-?[A-Za-z_][\\w-]*(?=[ \\t]*:))");
  }
  const strings = (config.strings ?? []).map(stringPattern);
  if (strings.length) parts.push(`(?<string>${strings.join("|")})`);
  const numbers = [
    "\\b(?:0[xX][0-9a-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|\\d[\\d_]*(?:\\.\\d[\\d_]*)?(?:[eE][+-]?\\d+)?)\\b",
  ];
  if (config.colorHex) numbers.unshift("#[0-9a-fA-F]{3,8}\\b");
  parts.push(`(?<number>${numbers.join("|")})`);
  if (config.variablePattern) parts.push(`(?<variable>${config.variablePattern})`);
  parts.push("(?<word>[A-Za-z_$][\\w$]*)");
  return parts.join("|");
}

const PARSED_CONFIGS: Record<string, ParsedConfig> = {};
for (const [id, config] of Object.entries(LANGUAGE_CONFIGS)) {
  const normalize = (value: string) =>
    config.caseInsensitive ? value.toLowerCase() : value;
  PARSED_CONFIGS[id] = {
    ...config,
    keywordSet: new Set(words(config.keywords ?? "").map(normalize)),
    typeSet: new Set(words(config.types ?? "").map(normalize)),
    pattern: buildPattern(config),
  };
}

function toLines(tokens: CodeToken[]): CodeToken[][] {
  const lines: CodeToken[][] = [[]];
  for (const token of tokens) {
    if (!token.text) continue;
    const parts = token.text.split("\n");
    parts.forEach((part, index) => {
      if (index > 0) lines.push([]);
      if (part) lines[lines.length - 1].push({ text: part, kind: token.kind });
    });
  }
  return lines;
}

function tokenizeGeneric(
  source: string,
  language: string,
  config: ParsedConfig,
  allowKeyValue = true,
): CodeToken[] {
  const tokens: CodeToken[] = [];
  const push = (text: string, kind: TokenKind) => {
    if (text) tokens.push({ text, kind });
  };
  const regex = new RegExp(config.pattern, "gm");
  let index = 0;
  let braceDepth = 0;

  while (index < source.length) {
    if (config.keyValue && allowKeyValue && (index === 0 || source[index - 1] === "\n")) {
      const rest = source.slice(index);
      if (config.sections) {
        const section = /^([ \t]*)(\[\[?[^\]\n]*\]\]?)/.exec(rest);
        if (section) {
          push(section[1], "plain");
          push(section[2], "meta");
          index += section[0].length;
          continue;
        }
      }
      const bullet = /^([ \t]*)(-\s+)/.exec(rest);
      const offset = bullet ? bullet[0].length : 0;
      const key = /^([ \t]*)([A-Za-z0-9_.\-/"]+)([ \t]*[:=])/.exec(
        rest.slice(offset),
      );
      if (key) {
        if (bullet) {
          push(bullet[1], "plain");
          push(bullet[2], "operator");
        }
        push(key[1], "plain");
        push(key[2], "property");
        push(key[3], "operator");
        index += offset + key[0].length;
        continue;
      }
    }

    regex.lastIndex = index;
    const match = regex.exec(source);
    if (!match) {
      push(source.slice(index), "plain");
      break;
    }
    if (match.index > index) {
      const gap = source.slice(index, match.index);
      push(gap, "plain");
      if (config.cssProperty) {
        for (const char of gap) {
          if (char === "{") braceDepth += 1;
          else if (char === "}") braceDepth = Math.max(0, braceDepth - 1);
        }
      }
      index = match.index;
      continue;
    }
    const groups = match.groups ?? {};
    const text = match[0];
    let kind: TokenKind = "plain";
    if (groups.comment !== undefined) kind = "comment";
    else if (groups.meta !== undefined) kind = "meta";
    else if (groups.property !== undefined) {
      kind = config.cssProperty && braceDepth === 0 ? "plain" : "property";
    } else if (groups.string !== undefined) kind = "string";
    else if (groups.number !== undefined) kind = "number";
    else if (groups.variable !== undefined) kind = "variable";
    else if (groups.decorator !== undefined) kind = "meta";
    else if (groups.word !== undefined) {
      const lookup = config.caseInsensitive ? text.toLowerCase() : text;
      if (config.keywordSet.has(lookup)) {
        kind = "keyword";
      } else if (config.typeSet.has(lookup)) {
        kind = "type";
      } else {
        let next = match.index + text.length;
        while (next < source.length && (source[next] === " " || source[next] === "\t")) {
          next += 1;
        }
        const nextChar = source[next];
        if (nextChar === "(" || (language === "rust" && nextChar === "!")) {
          kind = "function";
        }
      }
    }
    push(text, kind);
    index = regex.lastIndex;
  }
  return tokens;
}

function tokenizeKeyValueLines(
  source: string,
  language: string,
  config: ParsedConfig,
): CodeToken[] {
  const tokens: CodeToken[] = [];
  const lines = source.split("\n");
  lines.forEach((line, index) => {
    const prefix = /^([ \t]*)(-\s+)?/.exec(line) ?? ["", "", ""];
    const indent = prefix[1];
    const bullet = prefix[2] ?? "";
    const after = line.slice(indent.length + bullet.length);
    let handled = false;
    if (!bullet && config.sections) {
      const section = /^(\[\[?[^\]\n]*\]\]?)/.exec(after);
      if (section) {
        if (indent) tokens.push({ text: indent, kind: "plain" });
        tokens.push({ text: section[1], kind: "meta" });
        const rest = after.slice(section[1].length);
        if (rest) tokens.push({ text: rest, kind: "plain" });
        handled = true;
      }
    }
    if (!handled) {
      const key = /^([A-Za-z0-9_.\-/"]+)([ \t]*[:=])/.exec(after);
      if (key) {
        if (indent) tokens.push({ text: indent, kind: "plain" });
        if (bullet) tokens.push({ text: bullet, kind: "operator" });
        tokens.push({ text: key[1], kind: "property" });
        tokens.push({ text: key[2], kind: "operator" });
        const value = after.slice(key[0].length);
        tokens.push(...tokenizeGeneric(value, language, config, false));
        handled = true;
      }
    }
    if (!handled) {
      if (indent) tokens.push({ text: indent, kind: "plain" });
      if (bullet) tokens.push({ text: bullet, kind: "operator" });
      const rest = bullet ? after : line;
      tokens.push(...tokenizeGeneric(rest, language, config, false));
    }
    if (index < lines.length - 1) {
      tokens.push({ text: "\n", kind: "plain" });
    }
  });
  return tokens;
}

function tokenizeMarkup(source: string): CodeToken[] {
  const tokens: CodeToken[] = [];
  const push = (text: string, kind: TokenKind) => {
    if (text) tokens.push({ text, kind });
  };
  let i = 0;
  while (i < source.length) {
    if (source.startsWith("<!--", i)) {
      const end = source.indexOf("-->", i + 4);
      const stop = end === -1 ? source.length : end + 3;
      push(source.slice(i, stop), "comment");
      i = stop;
      continue;
    }
    if (source.startsWith("<![CDATA[", i)) {
      const end = source.indexOf("]]>", i + 9);
      const stop = end === -1 ? source.length : end + 3;
      push(source.slice(i, stop), "string");
      i = stop;
      continue;
    }
    if (source.startsWith("<!", i) || source.startsWith("<?", i)) {
      const marker = source.startsWith("<?", i) ? "?>" : ">";
      const end = source.indexOf(marker, i + 2);
      const stop = end === -1 ? source.length : end + marker.length;
      push(source.slice(i, stop), "meta");
      i = stop;
      continue;
    }
    if (source[i] !== "<") {
      const next = source.indexOf("<", i);
      if (next === -1) {
        push(source.slice(i), "plain");
        break;
      }
      push(source.slice(i, next), "plain");
      i = next;
      continue;
    }
    const open = /^(<\/?)([A-Za-z_][\w:.-]*)/.exec(source.slice(i));
    if (!open) {
      push("<", "plain");
      i += 1;
      continue;
    }
    push(open[1], "operator");
    push(open[2], "tag");
    i += open[0].length;
    let closed = false;
    while (i < source.length) {
      if (source.startsWith("/>", i)) {
        push("/>", "operator");
        i += 2;
        closed = true;
        break;
      }
      if (source[i] === ">") {
        push(">", "operator");
        i += 1;
        closed = true;
        break;
      }
      const attr =
        /^(\s+)([A-Za-z_][\w:.-]*)(?:(\s*=\s*)("[^"]*"|'[^']*'|[^\s>]+))?/.exec(
          source.slice(i),
        );
      if (attr) {
        push(attr[1], "plain");
        push(attr[2], "attr");
        if (attr[3]) {
          push(attr[3], "plain");
          push(attr[4], "string");
        }
        i += attr[0].length;
        continue;
      }
      push(source[i], "plain");
      i += 1;
    }
    if (!closed) break;
  }
  return tokens;
}

function tokenizeDiff(source: string): CodeToken[] {
  const lines = source.split("\n");
  const tokens: CodeToken[] = [];
  lines.forEach((line, index) => {
    let kind: TokenKind = "plain";
    if (/^(\+\+\+|---|diff |index |new file|deleted file|similarity|rename )/.test(line)) {
      kind = "meta";
    } else if (/^@@/.test(line)) {
      kind = "type";
    } else if (line.startsWith("+")) {
      kind = "inserted";
    } else if (line.startsWith("-")) {
      kind = "deleted";
    }
    tokens.push({ text: line + (index < lines.length - 1 ? "\n" : ""), kind });
  });
  return tokens;
}

const EXTENSION_LANGUAGE: Record<string, string> = {
  sh: "shell",
  bash: "shell",
  zsh: "shell",
  fish: "shell",
  ksh: "shell",
  ps1: "powershell",
  psm1: "powershell",
  bat: "batch",
  cmd: "batch",
  py: "python",
  pyw: "python",
  js: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  jsx: "javascript",
  ts: "typescript",
  mts: "typescript",
  cts: "typescript",
  tsx: "typescript",
  rs: "rust",
  go: "go",
  java: "java",
  kt: "kotlin",
  kts: "kotlin",
  cs: "csharp",
  c: "c",
  h: "c",
  cpp: "cpp",
  cc: "cpp",
  cxx: "cpp",
  hpp: "cpp",
  hh: "cpp",
  swift: "swift",
  dart: "dart",
  rb: "ruby",
  php: "php",
  lua: "lua",
  sql: "sql",
  json: "json",
  jsonc: "jsonc",
  yml: "yaml",
  yaml: "yaml",
  toml: "toml",
  ini: "ini",
  cfg: "ini",
  conf: "ini",
  env: "ini",
  properties: "ini",
  css: "css",
  scss: "scss",
  less: "scss",
  html: "html",
  htm: "html",
  vue: "html",
  svelte: "html",
  xml: "xml",
  svg: "xml",
  xhtml: "xml",
  xsl: "xml",
  diff: "diff",
  patch: "diff",
};

const LANGUAGE_ALIASES: Record<string, string> = {
  sh: "shell",
  bash: "shell",
  zsh: "shell",
  shell: "shell",
  console: "shell",
  powershell: "powershell",
  ps: "powershell",
  ps1: "powershell",
  bat: "batch",
  batch: "batch",
  cmd: "batch",
  py: "python",
  python: "python",
  python3: "python",
  js: "javascript",
  javascript: "javascript",
  jsx: "javascript",
  mjs: "javascript",
  ts: "typescript",
  typescript: "typescript",
  tsx: "typescript",
  rs: "rust",
  rust: "rust",
  golang: "go",
  go: "go",
  java: "java",
  kt: "kotlin",
  kotlin: "kotlin",
  cs: "csharp",
  csharp: "csharp",
  "c#": "csharp",
  c: "c",
  h: "c",
  cpp: "cpp",
  "c++": "cpp",
  cxx: "cpp",
  cc: "cpp",
  swift: "swift",
  dart: "dart",
  rb: "ruby",
  ruby: "ruby",
  php: "php",
  lua: "lua",
  sql: "sql",
  json: "json",
  jsonc: "jsonc",
  yml: "yaml",
  yaml: "yaml",
  toml: "toml",
  ini: "ini",
  env: "ini",
  dotenv: "ini",
  css: "css",
  scss: "scss",
  sass: "scss",
  less: "scss",
  html: "html",
  htm: "html",
  vue: "html",
  svelte: "html",
  xml: "xml",
  svg: "xml",
  xhtml: "xml",
  dockerfile: "dockerfile",
  docker: "dockerfile",
  makefile: "makefile",
  make: "makefile",
  mk: "makefile",
  diff: "diff",
  patch: "diff",
};

export function languageFromFileName(fileName: string): string {
  const lower = fileName.toLowerCase();
  const base = lower.split("/").pop() ?? lower;
  if (base === "dockerfile" || base.startsWith("dockerfile.")) return "dockerfile";
  if (base === "makefile" || base === "gnumakefile" || base === "bsdmakefile") {
    return "makefile";
  }
  if (base === ".env" || base.startsWith(".env.") || base.endsWith(".env")) {
    return "ini";
  }
  const dot = base.lastIndexOf(".");
  if (dot === -1) return "plain";
  const ext = base.slice(dot + 1);
  return EXTENSION_LANGUAGE[ext] ?? "plain";
}

export function normalizeLanguage(input: string): string {
  const value = input.trim().toLowerCase();
  if (!value) return "plain";
  const alias = LANGUAGE_ALIASES[value] ?? value;
  if (alias === "markdown" || alias === "md") return "plain";
  if (alias === "text" || alias === "txt" || alias === "plaintext") return "plain";
  return PARSED_CONFIGS[alias] ? alias : "plain";
}

export function highlightTokens(source: string, languageInput: string): CodeToken[] {
  const normalized = normalizeLanguage(languageInput);
  const code = source.replace(/\r\n?/g, "\n");
  if (normalized === "html" || normalized === "xml") return tokenizeMarkup(code);
  if (normalized === "diff") return tokenizeDiff(code);
  const config = PARSED_CONFIGS[normalized];
  if (!config) return [{ text: code, kind: "plain" }];
  if (config.keyValue) return tokenizeKeyValueLines(code, normalized, config);
  return tokenizeGeneric(code, normalized, config);
}

export function highlightLines(source: string, languageInput: string): CodeToken[][] {
  return toLines(highlightTokens(source, languageInput));
}

export function languageLabel(languageInput: string): string {
  const normalized = normalizeLanguage(languageInput);
  return normalized === "plain" ? "text" : normalized;
}
