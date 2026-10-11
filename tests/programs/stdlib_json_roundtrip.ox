// JSON round-trip: parse a document, query and modify it, serialize it back.
fn total_price(items) {
    let sum = 0.0
    for it in items {
        sum += it["price"] * float(it["qty"])
    }
    return sum
}
fn main() {
    let text = "{{\"id\": 7, \"name\": \"caf\\u00e9 \\\"ox\\\"\", \"tags\": [\"a\", \"b\"], \"items\": [{{\"price\": 2.5, \"qty\": 4}}, {{\"price\": 10.0, \"qty\": 1}}], \"meta\": null, \"ok\": true}}"
    let doc = unwrap(json_parse(text))
    print(doc["name"])
    print(len(doc["items"]))
    print(format_float(total_price(doc["items"]), 2))
    doc["tags"] = push(doc["tags"], "c")
    doc["id"] = doc["id"] + 1
    doc = map_remove(doc, "meta")
    let compact = unwrap(json_stringify(doc))
    print(compact)
    let again = unwrap(json_parse(compact))
    print(unwrap(json_stringify(again)) == compact)
    print(unwrap(json_pretty(map_set(map_new(), "list", [1, [2, 3], map_new()]))))
    match json_parse("{{\"a\": [1, 2,") {
        Result::Ok(v) => print("parsed?!"),
        Result::Err(e) => print(e)
    }
}
