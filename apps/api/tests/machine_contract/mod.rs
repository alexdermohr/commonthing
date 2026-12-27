//! Checks real answers against the published payload contract, so that the
//! contract cannot drift away from what the API does.
//!
//! It understands only the JSON Schema words the contracts use and fails on any
//! other, so a schema never looks checked while it is not.

use std::sync::LazyLock;

use serde_json::Value;

static PAYLOADS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../contracts/machine/payloads.json"))
        .expect("payload contract")
});
static CONVERSATION: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../contracts/domain/conversation.schema.json"
    ))
    .expect("conversation contract")
});
static MESSAGE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../contracts/domain/message.schema.json"
    ))
    .expect("message contract")
});
static NODE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../contracts/domain/node.schema.json"
    ))
    .expect("node contract")
});

/// The listed operation a request belongs to, with its key in the contract.
fn operation(method: &str, path: &str) -> Option<(&'static String, &'static Value)> {
    let path = format!("/api{}", path.split('?').next().unwrap_or_default());
    let asked: Vec<&str> = path.split('/').collect();
    PAYLOADS["operations"]
        .as_object()
        .expect("operations")
        .iter()
        .filter(|(key, _)| {
            let (listed_method, listed) = key.split_once(' ').expect("method and path");
            let listed: Vec<&str> = listed.split('/').collect();
            listed_method == method
                && listed.len() == asked.len()
                && listed
                    .iter()
                    .zip(&asked)
                    .all(|(listed, asked)| listed.starts_with('{') || listed == asked)
        })
        // `/a/me` is listed next to `/a/{id}`: the literal path wins.
        .min_by_key(|(key, _)| key.matches('{').count())
}

pub fn assert_answer(method: &str, path: &str, status: u16, answer: &Value) {
    let Some((key, operation)) = operation(method, path) else {
        return;
    };
    let status_text = status.to_string();
    // A failed node If-Match returns the current resource as JSON, not a Problem.
    let named = if status < 400 || operation["responses"].get(&status_text).is_some() {
        operation["responses"]
            .get(&status_text)
            .unwrap_or_else(|| panic!("{key} does not list status {status}"))
            .clone()
    } else {
        // Account operations name their own reasons in `error`.
        let listed = [
            (&operation["refusals"], "error"),
            (&operation["refusals"], "code"),
            (&PAYLOADS["common_refusals"], "code"),
        ];
        assert!(
            listed.iter().any(|(refusals, field)| {
                refusals
                    .get(&status_text)
                    .and_then(Value::as_array)
                    .is_some_and(|codes| codes.contains(&answer[*field]))
            }),
            "{key} does not list this refusal for {status}: {answer}"
        );
        operation
            .get("problem")
            .cloned()
            .unwrap_or_else(|| "Problem".into())
    };
    let checked = match &named {
        Value::String(name) => check(schema(name), answer),
        Value::Array(names) => answer
            .as_array()
            .ok_or_else(|| "not a list".to_string())
            .and_then(|items| {
                let name = names[0].as_str().expect("schema name");
                items.iter().try_for_each(|item| check(schema(name), item))
            }),
        _ if answer.is_null() => Ok(()),
        _ => Err("not empty".to_string()),
    };
    if let Err(reason) = checked {
        panic!("{key} {status} breaks its contract: {reason}\n{answer}");
    }
}

fn schema(name: &str) -> &'static Value {
    match name {
        "Conversation" => &CONVERSATION,
        "Message" => &MESSAGE,
        "Node" => &NODE,
        _ => PAYLOADS["schemas"]
            .get(name)
            .unwrap_or_else(|| panic!("unknown schema {name}")),
    }
}

fn has_type(value: &Value, name: &str) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => panic!("unknown type {name}"),
    }
}

pub fn check(schema: &Value, value: &Value) -> Result<(), String> {
    let words = schema.as_object().expect("schema object");
    for (word, rule) in words {
        let length = value.as_str().map(|text| text.chars().count() as u64);
        let entries = value
            .as_array()
            .map(|items| items.len() as u64)
            .or_else(|| value.as_object().map(|fields| fields.len() as u64));
        let limit = rule.as_u64();
        let holds = match word.as_str() {
            "$schema" | "$id" | "title" | "description" | "default" => true,
            // Read together with `if`.
            "then" | "else" => true,
            "$ref" => {
                let name = rule.as_str().and_then(|path| path.rsplit('/').next());
                check(self::schema(name.expect("schema name")), value)?;
                true
            }
            "type" => match rule {
                Value::String(name) => has_type(value, name),
                names => names
                    .as_array()
                    .expect("types")
                    .iter()
                    .any(|name| has_type(value, name.as_str().expect("type"))),
            },
            "enum" => rule.as_array().expect("enum").contains(value),
            "const" => rule == value,
            "minLength" => length.is_none_or(|length| length >= limit.expect("limit")),
            "maxLength" => length.is_none_or(|length| length <= limit.expect("limit")),
            "minimum" => value
                .as_f64()
                .is_none_or(|n| n >= rule.as_f64().expect("limit")),
            "maximum" => value
                .as_f64()
                .is_none_or(|n| n <= rule.as_f64().expect("limit")),
            "maxItems" => entries.is_none_or(|count| count <= limit.expect("limit")),
            "minProperties" => entries.is_none_or(|count| count >= limit.expect("limit")),
            "format" => match (rule.as_str(), value.as_str()) {
                (_, None) => true,
                (Some("uuid"), Some(text)) => uuid::Uuid::parse_str(text).is_ok(),
                (Some("date-time"), Some(text)) => {
                    chrono::DateTime::parse_from_rfc3339(text).is_ok()
                }
                (format, _) => panic!("unknown format {format:?}"),
            },
            "required" => value.as_object().is_none_or(|fields| {
                rule.as_array()
                    .expect("required")
                    .iter()
                    .all(|name| fields.contains_key(name.as_str().expect("name")))
            }),
            "properties" => {
                for (name, rule) in rule.as_object().expect("properties") {
                    if let Some(field) = value.get(name) {
                        check(rule, field).map_err(|reason| format!("{name}: {reason}"))?;
                    }
                }
                true
            }
            "additionalProperties" => {
                assert_eq!(rule, false, "only closed objects are understood");
                value.as_object().is_none_or(|fields| {
                    fields
                        .keys()
                        .all(|name| words["properties"].get(name).is_some())
                })
            }
            "items" => {
                for item in value.as_array().into_iter().flatten() {
                    check(rule, item)?;
                }
                true
            }
            "allOf" => {
                for rule in rule.as_array().expect("allOf") {
                    check(rule, value)?;
                }
                true
            }
            "oneOf" => {
                let rules = rule.as_array().expect("oneOf").iter();
                rules.filter(|rule| check(rule, value).is_ok()).count() == 1
            }
            "if" => {
                let branch = if check(rule, value).is_ok() {
                    "then"
                } else {
                    "else"
                };
                if let Some(rule) = words.get(branch) {
                    check(rule, value)?;
                }
                true
            }
            _ => panic!("the contract check does not know the word {word}"),
        };
        if !holds {
            return Err(format!("{word} {rule} does not hold for {value}"));
        }
    }
    Ok(())
}

/// A request body the API accepted has to be one the contract allows.
pub fn assert_accepted_request(method: &str, path: &str, body: &Value) {
    let Some((key, operation)) = operation(method, path) else {
        return;
    };
    let name = operation["request"]
        .as_str()
        .unwrap_or_else(|| panic!("{key} lists no request"));
    if let Err(reason) = check(schema(name), body) {
        panic!("{key} accepted a request its contract forbids: {reason}\n{body}");
    }
}

#[test]
fn conditional_node_contract_distinguishes_stale_and_missing_versions() {
    use serde_json::json;
    let path = "/machine/v1/nodes/10692928-fec3-43ed-8640-f6f4627ee367";
    let current = json!({
        "id": "10692928-fec3-43ed-8640-f6f4627ee367",
        "title": "Werkstatt",
        "kind": "place",
        "created_at": "2026-12-27T09:00:00Z",
        "updated_at": "2026-12-27T09:02:00Z"
    });
    let missing = json!({"code": "machine_if_match_required", "message": "If-Match"});
    for method in ["PATCH", "PUT", "DELETE"] {
        let (_, mutation) = operation(method, path).expect("missing conditional mutation");
        assert_eq!(mutation["responses"]["412"], "Node");
        assert_answer(method, path, 412, &current);
        assert_answer(method, path, 428, &missing);
    }
    assert_accepted_request("PATCH", path, &json!({"info": null}));
    assert_accepted_request("PUT", path, &json!({"kind": "place", "title": "Werkstatt"}));
    assert!(check(schema("ReplaceNode"), &current).is_err());
    assert_answer(
        "DELETE",
        path,
        200,
        &json!({
            "node_id": current["id"],
            "node_state": "removed",
            "removed_edge_ids": [],
            "conversation": {"effect": "not_applicable"}
        }),
    );
}
