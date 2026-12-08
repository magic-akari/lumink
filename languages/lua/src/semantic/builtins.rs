//! Standard-library declaration identities from LuaLS 3.19.2's `meta/template`.
//! A spelling is consulted only after lexical binding has failed.

use std::collections::BTreeMap;

use crate::LuaVersion;

use super::values::{ValueId, Values};

pub(super) fn collect(values: &mut Values, version: LuaVersion) -> BTreeMap<String, ValueId> {
    let mut globals = BTreeMap::new();
    let unknown = values.unknown();
    let function = values.function(unknown);
    for name in [
        "assert",
        "collectgarbage",
        "dofile",
        "error",
        "getmetatable",
        "ipairs",
        "load",
        "loadfile",
        "next",
        "pairs",
        "pcall",
        "print",
        "rawequal",
        "rawget",
        "rawset",
        "require",
        "select",
        "setmetatable",
        "tonumber",
        "tostring",
        "type",
        "xpcall",
    ] {
        globals.insert(name.to_owned(), function);
    }
    // The loader declarations return an optional callable chunk.
    let loader = values.function(function);
    for name in ["load", "loadfile"] {
        globals.insert(name.to_owned(), loader);
    }
    // LuaLS retains version-marked basic declarations as deprecated meta
    // definitions. They still classify as library functions in newer runtimes.
    for name in [
        "getfenv", "setfenv", "unpack", "newproxy", "module", "rawlen", "warn",
    ] {
        globals.insert(name.to_owned(), function);
    }
    globals.insert("loadstring".to_owned(), loader);
    let arguments = values.table();
    globals.insert("arg".to_owned(), arguments);
    globals.insert("_VERSION".to_owned(), unknown);
    let global_table = values.table();
    globals.insert("_G".to_owned(), global_table);
    for (name, members) in [
        (
            "coroutine",
            "create isyieldable resume running status wrap yield close",
        ),
        (
            "debug",
            "debug gethook getinfo getlocal getmetatable getregistry getupvalue getuservalue sethook setlocal setmetatable setupvalue setuservalue traceback upvalueid upvaluejoin getfenv setfenv",
        ),
        (
            "io",
            "close flush input lines open output popen read tmpfile type write",
        ),
        (
            "math",
            "abs acos asin atan atan2 ceil cos cosh deg exp floor fmod frexp ldexp log log10 max min modf pow rad random randomseed sin sinh sqrt tan tanh tointeger type ult",
        ),
        (
            "os",
            "clock date difftime execute exit getenv remove rename setlocale time tmpname",
        ),
        ("package", "loadlib searchpath seeall"),
        (
            "string",
            "byte char dump find format gmatch gsub len lower match pack packsize rep reverse sub unpack upper",
        ),
        (
            "table",
            "concat foreach foreachi getn insert maxn move pack remove sort unpack",
        ),
    ] {
        let table = values.table();
        for member in members.split_whitespace() {
            values.write(table, member.to_owned().into(), function);
        }
        globals.insert(name.to_owned(), table);
    }
    if !matches!(
        version,
        LuaVersion::Lua51 | LuaVersion::Lua52 | LuaVersion::LuaJit
    ) {
        let utf8 = values.table();
        for member in ["char", "codepoint", "codes", "len", "offset"] {
            values.write(utf8, member.to_owned().into(), function);
        }
        globals.insert("utf8".to_owned(), utf8);
    }
    let bit_members = match version {
        LuaVersion::Lua52 => Some((
            "bit32",
            "arshift band bnot bor btest bxor extract replace lrotate lshift rrotate rshift",
        )),
        LuaVersion::LuaJit => Some((
            "bit",
            "arshift band bnot bor bxor lshift rshift rol ror bswap tobit tohex",
        )),
        _ => None,
    };
    if let Some((name, members)) = bit_members {
        let bit = values.table();
        for member in members.split_whitespace() {
            values.write(bit, member.to_owned().into(), function);
        }
        globals.insert(name.to_owned(), bit);
    }
    if version == LuaVersion::LuaJit {
        for name in ["jit", "ffi"] {
            let table = values.table();
            globals.insert(name.to_owned(), table);
        }
    }
    for (name, value) in &globals {
        values.write(global_table, name.clone().into(), *value);
    }
    globals
}
