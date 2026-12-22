//! Live effects bus (port of `src/look/bus.js`).
//!
//! Recipes in show `effectsBus.recipes`; runtime instances + FXGM per space.
//! Generators reuse wave / chase / random from `fx.rs` (pulse/wash → wave, chase → chase).

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use super::fx::{
    apply_fx_map, compile_fx, reanchor, FxAnchor, FxDef, FxInst, RateSpec,
};
use super::effects::{self, EffectDef, Generator};
use super::params::{lerp_param, progress};
use super::resolve::{GmRec, SpaceRuntime, SpaceState};
use super::show::{Entry, Show};

pub const BUS_KINDS: &[&str] = &["pulse", "wash", "chase"];

pub fn kind_to_fx_type(kind: &str) -> &'static str {
    if kind == "chase" {
        "chase"
    } else {
        "wave"
    }
}

#[derive(Debug, Clone)]
pub struct BusRecipe {
    pub fx: FxDef,
    pub kind: String,
    pub merge: String,
    pub clear_bus_on_cue_go: bool,
    pub level: f64,
}

#[derive(Debug, Clone)]
pub struct BusInst {
    pub id: String,
    pub recipe: String,
    pub at: f64,
    pub p0: f64,
    pub rel: Option<f64>,
    pub anchor: FxAnchor,
    pub rate: Option<RateSpec>,
    pub level: f64,
}

fn recipe_fx_defaults(kind: &str) -> Value {
    match kind {
        "chase" => json!({
            "type": "chase",
            "steps": [{ "intensity": 100 }, { "intensity": 0 }],
            "period": 1,
            "fade": 20,
            "spread": 100,
        }),
        "wash" => json!({
            "type": "wave",
            "param": "hue",
            "shape": "sine",
            "low": 0,
            "high": 360,
            "period": 30,
            "spread": 0,
        }),
        _ => json!({
            "type": "wave",
            "param": "intensity",
            "shape": "sine",
            "size": 30,
            "period": 1,
            "spread": 100,
        }),
    }
}

fn resolve_kind(raw: &Map<String, Value>) -> String {
    if let Some(k) = raw.get("kind").and_then(|v| v.as_str()) {
        if BUS_KINDS.contains(&k) {
            return k.to_string();
        }
    }
    if raw.get("type").and_then(|v| v.as_str()) == Some("chase") {
        return "chase".into();
    }
    if let Some(p) = raw.get("param").and_then(|v| v.as_str()) {
        if matches!(p, "hue" | "sat" | "cct" | "x" | "y") {
            return "wash".into();
        }
    }
    "pulse".into()
}

fn merge_json(defaults: Value, raw: &Map<String, Value>, type_: &str) -> Value {
    let mut out = defaults.as_object().cloned().unwrap_or_default();
    for (k, v) in raw {
        out.insert(k.clone(), v.clone());
    }
    out.insert("type".into(), Value::String(type_.into()));
    if raw.get("bpm").is_some() || raw.get("rate").is_some() {
        out.remove("period");
    }
    if raw.get("period").is_some() {
        out.remove("bpm");
        out.remove("rate");
    }
    if raw.get("low").is_some() || raw.get("high").is_some() {
        out.remove("size");
    }
    if raw.get("size").is_some() {
        out.remove("low");
        out.remove("high");
    }
    Value::Object(out)
}

/// Show-file recipe edit ({ op: 'recipe', id, recipe | null }).
pub fn recipe_edit(doc: &Value, cmd: &Value) -> Result<(Value, String), String> {
    let mut next = doc.clone();
    let root = next
        .as_object_mut()
        .ok_or_else(|| "SHOW MUST BE AN OBJECT".to_string())?;
    let bus = root
        .entry("effectsBus")
        .or_insert_with(|| json!({}));
    let bus = bus.as_object_mut().ok_or_else(|| "effectsBus must be an object".to_string())?;
    let recipes = bus
        .entry("recipes")
        .or_insert_with(|| json!({}));
    let recipes = recipes
        .as_object_mut()
        .ok_or_else(|| "effectsBus.recipes must be an object".to_string())?;
    let id = cmd
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "MISSING RECIPE ID".to_string())?;
    let word = cmd
        .get("recipe")
        .and_then(|r| r.get("name"))
        .and_then(|v| v.as_str())
        .or_else(|| recipes.get(id).and_then(|r| r.get("name")).and_then(|v| v.as_str()))
        .unwrap_or(id)
        .to_uppercase();
    if cmd.get("recipe").map(|v| v.is_null()).unwrap_or(false) {
        if !recipes.contains_key(id) {
            return Err(format!("NO RECIPE {id}"));
        }
        recipes.remove(id);
        return Ok((next, format!("DELETED RECIPE {word}")));
    }
    let Some(recipe) = cmd.get("recipe") else {
        return Err("RECIPE MUST BE AN OBJECT OR NULL".into());
    };
    let is_new = !recipes.contains_key(id);
    recipes.insert(id.to_string(), recipe.clone());
    Ok((
        next,
        format!(
            "{} RECIPE {}",
            if is_new { "RECORDED" } else { "UPDATED" },
            word
        ),
    ))
}

/// Compile one bus recipe. Callbacks mirror `compile_fx`.
pub fn compile_recipe(
    id: &str,
    raw: &Value,
    show: &Show,
    target_fixtures: &dyn Fn(&str, &str, &mut Vec<String>) -> Option<Vec<String>>,
    compile_set: &dyn Fn(
        &Value,
        &str,
        &str,
        &mut Vec<String>,
        &mut Vec<String>,
    ) -> Vec<Entry>,
    check_value: &dyn Fn(&str, &str, f64, &mut Vec<String>),
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
) -> Option<BusRecipe> {
    let where_ = format!("Bus recipe {id}");
    let Some(obj) = raw.as_object() else {
        errors.push(format!("{where_}: expected an object"));
        return None;
    };
    if let Some(k) = obj.get("kind") {
        if let Some(ks) = k.as_str() {
            if !BUS_KINDS.contains(&ks) {
                errors.push(format!("{where_}: kind must be pulse, wash or chase"));
                return None;
            }
        } else {
            errors.push(format!("{where_}: kind must be pulse, wash or chase"));
            return None;
        }
    }
    let bus_kind = resolve_kind(obj);
    let defaults = recipe_fx_defaults(&bus_kind);
    let type_ = match obj.get("type").and_then(|v| v.as_str()) {
        Some(t) if matches!(t, "wave" | "chase" | "random") => t.to_string(),
        _ => kind_to_fx_type(&bus_kind).to_string(),
    };
    let merged = merge_json(defaults, obj, &type_);
    let fx = compile_fx(
        id,
        &merged,
        show,
        target_fixtures,
        compile_set,
        check_value,
        errors,
        warnings,
        true,
    )?;
    let merge = obj
        .get("merge")
        .and_then(|v| v.as_str())
        .unwrap_or(if bus_kind == "pulse" { "htp" } else { "ltp" })
        .to_string();
    if merge != "ltp" && merge != "htp" {
        errors.push(format!("{where_}: merge must be ltp or htp"));
    }
    let level = obj.get("level").and_then(|v| v.as_f64()).unwrap_or(1.0);
    if !(level.is_finite() && (0.0..=1.0).contains(&level)) {
        errors.push(format!("{where_}: level must be 0..1"));
    }
    Some(BusRecipe {
        fx,
        kind: bus_kind,
        merge,
        clear_bus_on_cue_go: obj
            .get("clearBusOnCueGo")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        level: if level.is_finite() && (0.0..=1.0).contains(&level) {
            level
        } else {
            1.0
        },
    })
}

/// FXGM 0..100; default 100 when unset. Same record shape as main GM.
pub fn fxgm_level(rt: &SpaceRuntime, now: f64) -> f64 {
    let Some(g) = &rt.fxgm else {
        return 100.0;
    };
    lerp_param(
        "intensity",
        g.from,
        g.level,
        progress(now, g.at, g.time, 0.0),
    )
}

pub fn bus_done(def: Option<&EffectDef>, inst: &BusInst, now: f64) -> bool {
    def.map_or(true, |d| effects::done(d, inst, now))
}

pub fn bus_release_at(def: &EffectDef, inst: &BusInst) -> Option<f64> {
    effects::release_at(def, inst)
}

pub fn bus_inst_level(def: &EffectDef, inst: &BusInst, now: f64) -> f64 {
    effects::level(def, inst, now)
}

pub fn bus_rate_hz(def: &EffectDef, rate: Option<&RateSpec>) -> f64 {
    effects::rate_hz(def, rate)
}

pub fn bus_reanchor(inst: &BusInst, now: f64, hz: f64) -> FxAnchor {
    reanchor(&as_fx_inst(inst), now, hz)
}

fn as_fx_inst(inst: &BusInst) -> FxInst {
    FxInst {
        fx: inst.recipe.clone(),
        at: inst.at,
        p0: inst.p0,
        rel: inst.rel,
        out: None,
        anchor: inst.anchor.clone(),
        rate: inst.rate.clone(),
    }
}

fn snap(state: &SpaceState) -> SpaceState {
    state
        .iter()
        .map(|(f, st)| (f.clone(), st.clone()))
        .collect()
}

/// Apply running instances after show FX, lowest priority first. Strength is
/// fade x instance.level x (FXGM / 100).
pub fn apply_bus(
    show: &Show,
    state: &mut SpaceState,
    insts: &[BusInst],
    now: f64,
    fxgm_pct: f64,
) {
    if insts.is_empty() || fxgm_pct <= 0.0 {
        return;
    }
    let mut ordered: Vec<(&EffectDef, &BusInst)> = insts
        .iter()
        .filter_map(|i| show.effects.get(&i.recipe).map(|d| (d, i)))
        .collect();
    ordered.sort_by(|a, b| {
        a.0.priority
            .cmp(&b.0.priority)
            .then(a.1.at.partial_cmp(&b.1.at).unwrap_or(std::cmp::Ordering::Equal))
    });
    for (def, inst) in ordered {
        let scale = inst.level * (fxgm_pct / 100.0);
        if scale <= 0.0 {
            continue;
        }
        let Generator::Legacy(recipe) = &def.generator else {
            def.apply(show, state, effects::cycles(inst, now), effects::level(def, inst, now) * scale);
            continue;
        };
        let fx_map: IndexMap<String, FxDef> = [(inst.recipe.clone(), recipe.fx.clone())].into_iter().collect();
        let before = snap(state);
        apply_fx_map(show, &fx_map, state, &[as_fx_inst(inst)], now);
        if scale >= 1.0 - 1e-12 {
            continue;
        }
        for (f, st) in state.iter_mut() {
            let prev = before.get(f);
            let keys: Vec<String> = st.keys().cloned().collect();
            for p in keys {
                if p == "_cm" {
                    continue;
                }
                let v = st.get(&p).copied().unwrap_or(0.0);
                let u = prev.and_then(|m| m.get(&p)).copied().unwrap_or(0.0);
                if (v - u).abs() < 1e-12 {
                    continue;
                }
                st.insert(p.clone(), lerp_param(&p, u, v, scale));
            }
            if st.get("_cm").is_none() {
                if let Some(cm) = prev.and_then(|m| m.get("_cm")).copied() {
                    st.insert("_cm".into(), cm);
                }
            }
        }
    }
}

pub fn bus_status_row(r: &EffectDef, inst: &BusInst, now: f64, fxgm_pct: f64) -> Value {
    let fade = bus_inst_level(r, inst, now);
    let lvl = (fade * inst.level * (fxgm_pct / 100.0) * 100.0).round() as i64;
    let hz = (inst.anchor.hz * 1000.0).round() / 1000.0;
    let mut o = json!({
        "id": inst.id,
        "recipe": inst.recipe,
        "kind": r.kind(),
        "level": lvl,
        "hz": hz,
    });
    if let Some(rate) = &inst.rate {
        let rate_v = if let Some(hz) = rate.hz {
            json!({ "hz": hz })
        } else if let Some(bpm) = rate.bpm {
            json!({ "bpm": bpm })
        } else if let Some(period) = rate.period {
            json!({ "period": period })
        } else {
            json!({})
        };
        o.as_object_mut().unwrap().insert("rate".into(), rate_v);
    }
    o
}

/// Keep GmRec alias used for FXGM storage on SpaceRuntime.
pub type FxgmRec = GmRec;
