use super::component::consumption_entries;
use super::paint::color;
use super::{Kv, MAX_EXPR_DEPTH, Mapper, Obj, Value, View, guid, json, num, ref_guid};

impl<'a> Mapper<'a> {
    /// Layer `v`'s variable bindings (`boundVariables`, and the text style's) and its explicitly
    /// set modes (`explicitVariableModes`) into `o`, in the REST shape. Variables and collections
    /// named by library asset resolve to their newest copy in the file.
    pub(super) fn variable_bindings(&mut self, o: &mut Obj, v: &View<'a>) {
        let mut bound = Obj::new();
        let mut text_bound = Obj::new();
        for e in v.get("variableConsumptionMap").and_then(|m| m.get("entries")).map(Kv::list).unwrap_or_default() {
            let Some(var) = alias(e.get("variableData")) else { continue };
            let a = json!({"type": "VARIABLE_ALIAS", "id": var});
            let field = e.get("variableField").and_then(Kv::str).unwrap_or("");
            match (binding_key(field), text_binding_key(field)) {
                (Some(k), _) => {
                    bound.insert(k.into(), a);
                }
                (_, Some(k)) => {
                    text_bound.insert(k.into(), a);
                }
                _ if field == "CORNER_RADIUS" => {
                    for k in ["topLeftRadius", "topRightRadius", "bottomLeftRadius", "bottomRightRadius"] {
                        bound.insert(k.into(), a.clone());
                    }
                }
                _ if field.starts_with("BORDER_") => {
                    let side = match field {
                        "BORDER_TOP_WEIGHT" => "strokeTopWeight",
                        "BORDER_RIGHT_WEIGHT" => "strokeRightWeight",
                        "BORDER_BOTTOM_WEIGHT" => "strokeBottomWeight",
                        _ => "strokeLeftWeight",
                    };
                    bound.insert(side.into(), a);
                }
                _ if field == "WIDTH" || field == "HEIGHT" => {
                    let axis = if field == "WIDTH" { "x" } else { "y" };
                    let size = bound.entry("size").or_insert_with(|| json!({}));
                    size[axis] = a;
                }
                _ => self.warn(format!("variables bound to {} are not imported from .fig files yet", field.to_ascii_lowercase().replace('_', " "))),
            }
        }
        // A text layer can also take its text from a variable through its property bindings.
        if !bound.contains_key("characters")
            && let Some(var) = consumption_entries(v)
                .into_iter()
                .find(|e| e.get("variableField").and_then(Kv::str) == Some("TEXT_DATA"))
                .and_then(|e| alias(e.get("variableData")))
        {
            bound.insert("characters".into(), json!({"type": "VARIABLE_ALIAS", "id": var}));
        }
        if !bound.is_empty() {
            o.insert("boundVariables".into(), Value::Object(bound));
        }
        // (The text style itself is added after this: it keeps these.)
        if !text_bound.is_empty() {
            o.insert("style".into(), json!({"boundVariables": text_bound}));
        }
        let mut modes = Obj::new();
        let mut lost = false;
        for e in v.get("variableModeBySetMap").and_then(|m| m.get("entries")).map(Kv::list).unwrap_or_default() {
            let (Some(set), Some(mode)) = (e.get("variableSetID"), e.get("variableModeID").and_then(guid)) else { continue };
            match self.collection_id(set) {
                Some(id) => {
                    modes.insert(id, json!(mode));
                }
                // A mode of a collection neither named by guid nor resolvable in the file.
                None if set.get("guid").is_some() || set.get("assetRef").is_some() => lost = true,
                None => {}
            }
        }
        if lost {
            self.warn("variable modes of collections that aren't in the file were skipped");
        }
        if !modes.is_empty() {
            o.insert("explicitVariableModes".into(), Value::Object(modes));
        }
    }
}

/// The REST `boundVariables` key of a bound layer field.
fn binding_key(field: &str) -> Option<&'static str> {
    Some(match field {
        "STROKE_WEIGHT" => "strokeWeight",
        "STACK_SPACING" => "itemSpacing",
        "STACK_COUNTER_SPACING" => "counterAxisSpacing",
        "STACK_PADDING_LEFT" => "paddingLeft",
        "STACK_PADDING_TOP" => "paddingTop",
        "STACK_PADDING_RIGHT" => "paddingRight",
        "STACK_PADDING_BOTTOM" => "paddingBottom",
        "VISIBLE" => "visible",
        "TEXT_DATA" => "characters",
        "OPACITY" => "opacity",
        "MIN_WIDTH" => "minWidth",
        "MAX_WIDTH" => "maxWidth",
        "MIN_HEIGHT" => "minHeight",
        "MAX_HEIGHT" => "maxHeight",
        "RECTANGLE_TOP_LEFT_CORNER_RADIUS" => "topLeftRadius",
        "RECTANGLE_TOP_RIGHT_CORNER_RADIUS" => "topRightRadius",
        "RECTANGLE_BOTTOM_LEFT_CORNER_RADIUS" => "bottomLeftRadius",
        "RECTANGLE_BOTTOM_RIGHT_CORNER_RADIUS" => "bottomRightRadius",
        _ => return None,
    })
}

/// The REST text style `boundVariables` key of a bound text field.
fn text_binding_key(field: &str) -> Option<&'static str> {
    Some(match field {
        "FONT_SIZE" => "fontSize",
        "FONT_FAMILY" => "fontFamily",
        "FONT_STYLE" => "fontStyle",
        "LETTER_SPACING" => "letterSpacing",
        "LINE_HEIGHT" => "lineHeight",
        "PARAGRAPH_SPACING" => "paragraphSpacing",
        "PARAGRAPH_INDENT" => "paragraphIndent",
        _ => return None,
    })
}

/// A `VariableData` (literal, variable reference or expression) in the REST shape; `None` for
/// kinds a prototype can't evaluate.
pub(super) fn variable_data(d: &Kv, depth: usize) -> Option<Value> {
    let v = d.get("value")?;
    let ty = d.get("dataType").and_then(Kv::str)?;
    let value = match ty {
        "ALIAS" => json!({"type": "VARIABLE_ALIAS", "id": v.get("alias").and_then(ref_guid)?}),
        "EXPRESSION" if depth < MAX_EXPR_DEPTH => {
            let e = v.get("expressionValue")?;
            let function = match e.get("expressionFunction").and_then(Kv::str)? {
                "MULTIPLY" => "MULTIPLICATION",
                "DIVIDE" => "DIVISION",
                f => f,
            };
            let args = e.get("expressionArguments").map(Kv::list).unwrap_or_default();
            let args = args.iter().map(|x| variable_data(x, depth + 1)).collect::<Option<Vec<Value>>>()?;
            json!({"expressionFunction": function, "expressionArguments": args})
        }
        "BOOLEAN" => json!(v.get("boolValue").and_then(Kv::bool)?),
        "FLOAT" => json!(num(v, "floatValue").filter(|x| x.is_finite())?),
        "STRING" => json!(v.get("textValue").and_then(Kv::str)?),
        "COLOR" => color(v.get("colorValue")?),
        _ => return None,
    };
    let mut out = json!({"type": ty, "value": value});
    if let Some(r) = d.get("resolvedDataType").and_then(Kv::str) {
        out["resolvedType"] = json!(r);
    }
    Some(out)
}

/// The variable an `ALIAS` variable data points at: by guid, or by library asset (the newest copy
/// of it in the file).
pub(super) fn alias(d: Option<&Kv>) -> Option<String> {
    let d = d?;
    if d.get("dataType").and_then(Kv::str) != Some("ALIAS") {
        return None;
    }
    d.get("value").and_then(|v| v.get("alias")).and_then(super::VarCanon::resolve)
}

pub(super) fn variable_value(d: &Kv) -> Option<Value> {
    if let Some(a) = alias(Some(d)) {
        return Some(json!({"type": "VARIABLE_ALIAS", "id": a}));
    }
    let v = d.get("value")?;
    if let Some(c) = v.get("colorValue") {
        return Some(color(c));
    }
    if let Some(b) = v.get("boolValue").and_then(Kv::bool) {
        return Some(json!(b));
    }
    if let Some(x) = num(v, "floatValue") {
        return Some(json!(x));
    }
    v.get("textValue").and_then(Kv::str).map(|s| json!(s))
}

/// Each text layer in `node`'s tree that is bound to a string variable takes the variable's value
/// in the mode that applies to it: the nearest explicit mode for the variable's collection, from
/// the layer up, else the collection's default mode. Figma shows that value, not the layer's own
/// text or an instance's text override.
pub(super) fn show_bound_text(node: &mut Value, meta: &Value) {
    bound_text(node, meta, &mut Vec::new());
}

fn bound_text(node: &mut Value, meta: &Value, modes: &mut Vec<(String, String)>) {
    let outer = modes.len();
    if let Some(own) = node.get("explicitVariableModes").and_then(Value::as_object) {
        modes.extend(own.iter().filter_map(|(set, mode)| Some((set.clone(), mode.as_str()?.to_owned()))));
    }
    let bound = node.pointer("/boundVariables/characters/id").and_then(Value::as_str);
    if let Some(text) = bound.and_then(|id| variable_text(meta, id, modes))
        && let Some(o) = node.as_object_mut()
        && o.get("characters").and_then(Value::as_str) != Some(text.as_str())
    {
        // Run styles count the chars they were made for.
        o.remove("characterStyleOverrides");
        o.remove("styleOverrideTable");
        o.remove("_figLineStarts");
        o.insert("characters".into(), json!(text));
    }
    for child in node.get_mut("children").and_then(Value::as_array_mut).into_iter().flatten() {
        bound_text(child, meta, modes);
    }
    modes.truncate(outer);
}

/// Variable `id`'s string value in `modes` (the innermost last), following aliases.
fn variable_text(meta: &Value, id: &str, modes: &[(String, String)]) -> Option<String> {
    let mut id = id.to_owned();
    for _ in 0..MAX_EXPR_DEPTH {
        let var = meta.get("variables")?.get(&id)?;
        let set = var.get("variableCollectionId")?.as_str()?;
        let mode = match modes.iter().rev().find(|(s, _)| s == set) {
            Some((_, m)) => m.as_str(),
            None => meta.get("variableCollections")?.get(set)?.get("defaultModeId")?.as_str()?,
        };
        let value = var.get("valuesByMode")?.get(mode)?;
        if let Some(text) = value.as_str() {
            return Some(text.to_owned());
        }
        if value.get("type").and_then(Value::as_str) != Some("VARIABLE_ALIAS") {
            return None;
        }
        id = value.get("id")?.as_str()?.to_owned();
    }
    None
}
