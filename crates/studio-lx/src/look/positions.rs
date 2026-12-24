//! Talent positions: a space's seats (`spaces.<id>.talentPositions`), each with the KEY, FILL, BACK and SIDE group that
//! talent trims are applied to. Creating and editing them, and bringing them in from another QLX show.
//!
//! No console format QLX reads (Eos, grandMA) records talent positions, so there is nothing to import from those.

use serde_json::{json, Map, Value};

use super::program::{Done, Out, Stop};
use super::talent::ROLES;
use qlx_cli::util::name_key;

fn fail<T>(m: impl Into<String>) -> Result<T, Stop> { Err(Stop { message: m.into(), ask: None }) }
fn done(doc: Value, message: impl Into<String>) -> Out { Ok(Done { doc, message: message.into(), programmer: None }) }
fn up(s: &str) -> String { s.to_uppercase() }
fn s_of(v: &Value) -> &str { v.as_str().unwrap_or("") }

/// A position's name: its `name`, else its id.
fn name_of<'a>(id: &'a str, p: &'a Value) -> &'a str { p["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id) }

/// A role's group or fixture as the file holds it (`key`, or the older `roles.key`).
fn role_of<'a>(p: &'a Value, role: &str) -> Option<&'a str> {
    p[role].as_str().filter(|s| !s.is_empty()).or_else(|| p["roles"][role].as_str().filter(|s| !s.is_empty()))
}

fn positions_of(space: &Value) -> Vec<(&String, &Value)> {
    space["talentPositions"].as_object().map(|o| o.iter().filter(|(id, p)| !id.starts_with('_') && p.is_object()).collect()).unwrap_or_default()
}

fn find<'a>(space: &'a Value, r: &str) -> Option<&'a str> {
    let want = name_key(r);
    let all = positions_of(space);
    all.iter().find(|(id, _)| id.eq_ignore_ascii_case(r))
        .or_else(|| all.iter().find(|(id, p)| !want.is_empty() && name_key(name_of(id, p)) == want))
        .map(|(id, _)| id.as_str())
}

fn clean_name(v: &str) -> Result<String, Stop> {
    let name: String = v.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
    if name_key(&name).is_empty() { return fail("POSITION NEEDS A NAME"); }
    Ok(name)
}

fn new_id(space: &Value, name: &str) -> String {
    let base: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect::<String>()
        .split('_').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("_");
    let base = if base.is_empty() { "position".to_string() } else { base };
    let taken = |id: &str| !space["talentPositions"][id].is_null();
    if !taken(&base) { return base; }
    (2..).map(|n| format!("{base}_{n}")).find(|id| !taken(id)).unwrap()
}

fn fixtures_in<'a>(doc: &'a Value, space_id: &str) -> impl Iterator<Item = &'a str> {
    let listed = doc["spaces"][space_id]["fixtures"].as_array().into_iter().flatten().filter_map(|f| f.as_str());
    let id = space_id.to_string();
    let own = doc["fixtures"].as_object().into_iter().flat_map(|o| o.iter()).filter(move |(_, f)| f["space"].as_str() == Some(id.as_str())).map(|(k, _)| k.as_str());
    listed.chain(own)
}

/// `{ op: "position", space, position?: id, name?, key?, fill?, back?, side?, remove? }`. A role that is not in the
/// command is left as it is; null (or "") clears it.
pub fn edit(doc: &Value, cmd: &Value) -> Out {
    let sp = s_of(&cmd["space"]);
    if !doc["spaces"][sp].is_object() { return fail(format!("NO SPACE {}", up(sp))); }
    let space = &doc["spaces"][sp];
    let mut next = doc.clone();
    let existing = match cmd["position"].as_str().filter(|r| !r.is_empty()) {
        Some(r) => Some(find(space, r).map(String::from).ok_or_else(|| Stop { message: format!("NO POSITION {}", up(r)), ask: None })?),
        None => None,
    };
    if cmd["remove"] == true {
        let Some(id) = existing else { return fail("DELETE WHICH POSITION") };
        let name = up(name_of(&id, &space["talentPositions"][&id]));
        if let Some(o) = next["spaces"][sp]["talentPositions"].as_object_mut() { o.shift_remove(&id); }
        return done(next, format!("DELETED POSITION {name}"));
    }
    let name = match cmd["name"].as_str() { Some(n) => Some(clean_name(n)?), None => None };
    let (id, made) = match existing {
        Some(id) => (id, false),
        None => {
            let Some(n) = &name else { return fail("POSITION NEEDS A NAME") };
            if find(space, n).is_some() { return fail(format!("POSITION {} EXISTS", up(n))); }
            (new_id(space, n), true)
        }
    };
    if let (Some(n), false) = (&name, made) {
        if find(space, n).is_some_and(|other| other != id) { return fail(format!("POSITION {} EXISTS", up(n))); }
    }
    let mut p = if made { Map::new() } else { space["talentPositions"][&id].as_object().cloned().unwrap_or_default() };
    if let Some(n) = &name { p.insert("name".into(), json!(n)); }
    // The older `roles` object is read into the plain keys once, so there is one place to edit.
    if let Some(old) = p.remove("roles") {
        for role in ROLES { if !p.get(role).is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty())) { p.insert(role.into(), old[role].clone()); } }
    }
    for role in ROLES {
        let Some(v) = cmd.get(role) else { if made { p.insert(role.into(), Value::Null); } continue };
        match v.as_str().filter(|s| !s.is_empty()) {
            None => { p.insert(role.into(), Value::Null); }
            Some(r) => {
                if !doc["groups"][r].is_object() && !doc["fixtures"][r].is_object() { return fail(format!("NO GROUP {}", up(r))); }
                p.insert(role.into(), json!(r));
            }
        }
    }
    let shown = up(name_of(&id, &Value::Object(p.clone())));
    if !next["spaces"][sp]["talentPositions"].is_object() { next["spaces"][sp]["talentPositions"] = json!({}); }
    next["spaces"][sp]["talentPositions"][&id] = Value::Object(p);
    done(next, format!("{} POSITION {shown}", if made { "NEW" } else { "SET" }))
}

/// A group's fixtures, through any groups inside it.
fn members<'a>(doc: &'a Value, r: &'a str, seen: &mut Vec<&'a str>, out: &mut Vec<&'a str>) {
    if doc["fixtures"][r].is_object() { out.push(r); return; }
    if seen.contains(&r) { return; }
    seen.push(r);
    for m in doc["groups"][r]["members"].as_array().into_iter().flatten().filter_map(|m| m.as_str()) { members(doc, m, seen, out); }
}

/// The group or fixture here that stands for `r` of the other show: a group of the same name with a fixture in this
/// space, or the same fixture id. None when there is no such thing; a role is never guessed.
fn map_role(doc: &Value, space_id: &str, src: &Value, r: &str) -> Option<String> {
    let here: Vec<&str> = fixtures_in(doc, space_id).collect();
    if let Some(g) = src["groups"][r].as_object() {
        let want = name_key(g.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).unwrap_or(r));
        let used = |id: &str| { let mut out = vec![]; members(doc, id, &mut vec![], &mut out); out.iter().any(|f| here.contains(f)) };
        let same: Vec<&String> = doc["groups"].as_object().into_iter().flat_map(|o| o.iter())
            .filter(|(id, g)| name_key(g["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id)) == want && used(id))
            .map(|(id, _)| id).collect();
        return same.iter().find(|id| id.as_str() == r).or_else(|| same.first()).map(|id| id.to_string());
    }
    here.contains(&r).then(|| r.to_string())
}

/// The other show's space to read: the one asked for, else the one with this space's id or name, else its only one
/// with positions.
fn source_space<'a>(doc: &Value, src: &'a Value, cmd: &Value) -> Result<&'a Value, Stop> {
    let sp = s_of(&cmd["space"]);
    let asked = cmd["fromSpace"].as_str().filter(|s| !s.is_empty());
    let spaces: Vec<(&String, &Value)> = src["spaces"].as_object().map(|o| o.iter().filter(|(_, s)| !positions_of(s).is_empty()).collect()).unwrap_or_default();
    if spaces.is_empty() { return fail("NO TALENT POSITIONS IN THAT SHOW"); }
    let label = |id: &str, s: &Value| up(s["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id));
    let by = |r: &str| spaces.iter().find(|(id, s)| name_key(id) == name_key(r) || s["name"].as_str().is_some_and(|n| name_key(n) == name_key(r))).copied();
    let found = match asked {
        Some(r) => by(r),
        None => by(sp).or_else(|| doc["spaces"][sp]["name"].as_str().and_then(by)).or_else(|| (spaces.len() == 1).then(|| spaces[0])),
    };
    found.map(|(_, s)| s).ok_or_else(|| {
        let options: Vec<Value> = spaces.iter().map(|(id, s)| { let mut c = cmd.clone(); c["fromSpace"] = json!(id); json!({ "label": label(id, s), "cmd": c }) }).collect();
        let all = spaces.iter().map(|(id, s)| label(id, s)).collect::<Vec<_>>().join(", ");
        Stop { message: format!("PICK A SPACE OF THAT SHOW: {all}"), ask: Some(json!({ "question": "IMPORT FROM WHICH SPACE?", "options": options })) }
    })
}

/// `{ op: "positionimport", space, fromSpace?, replace?, skip? }` with `src`, the other show (or its spaces, groups and
/// fixtures). A position already here by name asks REPLACE or NEW ONLY. A role with no match keeps what it had.
pub fn import(doc: &Value, src: &Value, cmd: &Value) -> Out {
    let sp = s_of(&cmd["space"]);
    if !doc["spaces"][sp].is_object() { return fail(format!("NO SPACE {}", up(sp))); }
    let from = source_space(doc, src, cmd)?;
    let incoming = positions_of(from);
    let clash: Vec<String> = incoming.iter().filter(|(id, p)| find(&doc["spaces"][sp], name_of(id, p)).is_some()).map(|(id, p)| up(name_of(id, p))).collect();
    if !clash.is_empty() && cmd["replace"] != true && cmd["skip"] != true {
        let with = |k: &str| { let mut c = cmd.clone(); c[k] = json!(true); c };
        let mut options = vec![json!({ "label": "REPLACE", "cmd": with("replace") })];
        if clash.len() < incoming.len() { options.push(json!({ "label": "NEW ONLY", "cmd": with("skip") })); }
        let question = format!("REPLACE {}?", clash.join(", "));
        return Err(Stop { message: question.clone(), ask: Some(json!({ "question": question, "options": options })) });
    }
    let mut next = doc.clone();
    let (mut count, mut unmatched) = (0usize, Vec::<String>::new());
    for (src_id, p) in incoming {
        let name = clean_name(name_of(src_id, p))?;
        let existing = find(&next["spaces"][sp], &name).map(String::from);
        if existing.is_some() && cmd["skip"] == true { continue; }
        let id = existing.clone().unwrap_or_else(|| new_id(&next["spaces"][sp], &name));
        let mut o = existing.as_ref().and_then(|id| next["spaces"][sp]["talentPositions"][id].as_object().cloned()).unwrap_or_default();
        o.insert("name".into(), json!(name));
        for role in ROLES {
            let had = existing.as_ref().and_then(|id| role_of(&next["spaces"][sp]["talentPositions"][id], role)).map(String::from);
            let value = match role_of(p, role) {
                None => None,
                Some(r) => map_role(&next, sp, src, r).or_else(|| {
                    let word = up(src["groups"][r]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(r));
                    if !unmatched.contains(&word) { unmatched.push(word); }
                    had.clone()
                }),
            };
            o.insert(role.into(), value.map_or(Value::Null, Value::from));
        }
        o.remove("roles");
        if !next["spaces"][sp]["talentPositions"].is_object() { next["spaces"][sp]["talentPositions"] = json!({}); }
        next["spaces"][sp]["talentPositions"][&id] = Value::Object(o);
        count += 1;
    }
    if count == 0 { return fail("NOTHING NEW TO IMPORT"); }
    let missing = if unmatched.is_empty() { String::new() } else { format!(" · NOT IN THIS SHOW: {}", unmatched.join(", ")) };
    done(next, format!("IMPORTED {count} POSITION{}{missing}", if count == 1 { "" } else { "S" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show() -> Value {
        json!({
            "spaces": { "a": { "name": "Studio A", "fixtures": ["k1", "f1"], "talentPositions": { "desk": { "name": "Desk", "key": "g1" } } },
                        "b": { "name": "Studio B", "fixtures": ["z1"] } },
            "fixtures": { "k1": {}, "f1": {}, "z1": {} },
            "groups": { "g1": { "name": "Keys", "members": ["k1"] }, "g2": { "name": "Fill", "members": ["f1"] }, "g9": { "name": "Backs", "members": ["z1"] } },
        })
    }
    fn source() -> Value {
        json!({
            "spaces": { "x": { "name": "Studio A", "talentPositions": {
                "d": { "name": "Desk", "key": "g7", "fill": "g2", "back": "g3" },
                "w": { "name": "Weather Wall", "key": "g7" } } } },
            "groups": { "g7": { "name": "keys" }, "g2": { "name": "Set Wash" }, "g3": { "name": "Backs" } },
        })
    }
    fn ok(r: Out) -> (Value, String) { match r { Ok(d) => (d.doc, d.message), Err(e) => panic!("{}", e.message) } }
    fn no(r: Out) -> String { match r { Ok(d) => panic!("{}", d.message), Err(e) => e.message } }

    #[test]
    fn a_position_is_made_set_renamed_and_deleted() {
        let (d, m) = ok(edit(&show(), &json!({ "space": "a", "name": "Weather  Wall", "key": "g1" })));
        assert_eq!(m, "NEW POSITION WEATHER WALL");
        assert_eq!(d["spaces"]["a"]["talentPositions"]["weather_wall"], json!({ "name": "Weather Wall", "key": "g1", "fill": null, "back": null, "side": null }));
        let (d, _) = ok(edit(&d, &json!({ "space": "a", "position": "weather_wall", "fill": "g2", "key": null })));
        assert_eq!(d["spaces"]["a"]["talentPositions"]["weather_wall"]["fill"], "g2");
        assert_eq!(d["spaces"]["a"]["talentPositions"]["weather_wall"]["key"], Value::Null);
        let (d, _) = ok(edit(&d, &json!({ "space": "a", "position": "weather_wall", "name": "Wx" })));
        assert_eq!(d["spaces"]["a"]["talentPositions"]["weather_wall"]["name"], "Wx");
        assert_eq!(no(edit(&d, &json!({ "space": "a", "position": "desk", "name": "wx" }))), "POSITION WX EXISTS");
        assert_eq!(no(edit(&d, &json!({ "space": "a", "name": "desk" }))), "POSITION DESK EXISTS");
        assert_eq!(no(edit(&d, &json!({ "space": "a", "position": "desk", "key": "nope" }))), "NO GROUP NOPE");
        let (d, m) = ok(edit(&d, &json!({ "space": "a", "position": "desk", "remove": true })));
        assert_eq!(m, "DELETED POSITION DESK");
        assert!(d["spaces"]["a"]["talentPositions"]["desk"].is_null());
    }

    #[test]
    fn import_matches_groups_by_name_and_never_guesses() {
        let cmd = json!({ "space": "a" });
        match import(&show(), &source(), &cmd) {
            Err(Stop { message, ask: Some(a) }) => { assert_eq!(message, "REPLACE DESK?"); assert_eq!(a["options"][1]["label"], "NEW ONLY"); }
            _ => panic!("no question"),
        }
        let (d, m) = ok(import(&show(), &source(), &json!({ "space": "a", "replace": true })));
        let desk = &d["spaces"]["a"]["talentPositions"]["desk"];
        // g7 is KEYS there and g1 is KEYS here. g2 is another group there, so the id is not trusted.
        assert_eq!(desk["key"], "g1");
        assert_eq!(desk["fill"], Value::Null);
        // BACKS here has no fixture in Studio A.
        assert_eq!(desk["back"], Value::Null);
        assert_eq!(d["spaces"]["a"]["talentPositions"]["weather_wall"]["key"], "g1");
        assert_eq!(m, "IMPORTED 2 POSITIONS · NOT IN THIS SHOW: SET WASH, BACKS");
        let (d, m) = ok(import(&show(), &source(), &json!({ "space": "a", "skip": true })));
        assert_eq!(d["spaces"]["a"]["talentPositions"]["desk"], show()["spaces"]["a"]["talentPositions"]["desk"]);
        assert_eq!(m, "IMPORTED 1 POSITION");
    }

    #[test]
    fn import_picks_the_space_or_asks_for_one() {
        let mut src = source();
        src["spaces"]["y"] = json!({ "name": "News", "talentPositions": { "n": { "name": "News Desk" } } });
        src["spaces"]["x"]["name"] = json!("Other");
        assert_eq!(no(import(&show(), &src, &json!({ "space": "a" }))), "PICK A SPACE OF THAT SHOW: OTHER, NEWS");
        let (d, _) = ok(import(&show(), &src, &json!({ "space": "a", "fromSpace": "news" })));
        assert!(d["spaces"]["a"]["talentPositions"]["news_desk"].is_object());
        assert_eq!(no(import(&show(), &json!({ "spaces": {} }), &json!({ "space": "a" }))), "NO TALENT POSITIONS IN THAT SHOW");
    }
}
