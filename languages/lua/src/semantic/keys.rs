//! Convert native constant keys to semantic field identity, without formatting paths.

use super::values::FieldKey;
use emmylua_parser::LuaIndexKey;

pub(super) fn field_key(key: &LuaIndexKey) -> Option<FieldKey> {
    Some(match key {
        LuaIndexKey::String(token) => FieldKey::String(token.get_value()),
        LuaIndexKey::Name(token) => FieldKey::String(token.get_name_text().to_string()),
        LuaIndexKey::Integer(token) => FieldKey::Number(token.get_number_value().to_string()),
        LuaIndexKey::Idx(index) => FieldKey::Number(index.to_string()),
        // An expression's spelling does not establish its runtime key identity.
        LuaIndexKey::Expr(_) => return None,
    })
}
