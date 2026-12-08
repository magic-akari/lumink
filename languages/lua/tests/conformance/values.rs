use lumink_core::{Mode, tokenize};
use lumink_language_lua::Lua;

#[test]
fn literal_field_keys_do_not_alias_element_summaries_or_numeric_keys() {
    for source in [
        "local record = { callback = function() end, [\"*\"] = 0 }\nlocal selected = record[\"*\"]\nselected()\n",
        "local record = { [1] = function() end, [\"[1]\"] = 0 }\nlocal selected = record[\"[1]\"]\nselected()\n",
    ] {
        let document = tokenize(&mut Lua::default(), source, Mode::Combined).unwrap();
        let position = source.rfind("selected()").unwrap() as u32;
        let token = document
            .semantic_tokens()
            .iter()
            .find(|t| t.range.start == position)
            .unwrap();
        assert_eq!(
            document.metadata().legend.token_types[token.kind.0 as usize],
            "variable",
            "{source}"
        );
    }
}
