//! Variants-CIT (`Estecka/mc-Variants-CIT`) JSON module loader.
//!
//! Scans `assets/<ns>/variants-cit/**/*.json` (and `variants_cit/`) and compiles
//! `predicates`, `stored_enchantment` (`stored_entchantment`), `enchantment`, and
//! `component_data` modules into `horizon_optifine::cit::Rule` entries so they
//! share the same atlas, baking, and rendering pipeline as OptiFine CIT.

use horizon_optifine::cit::{
    ComponentTest, Damage, Glint, Hand, Kind, Literal, Rule, Source, ValueTest,
};
use horizon_optifine::matchers::{Name, RangeList, namespaced};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Load all Variants-CIT rules under `root/assets/<ns>/(variants-cit|variants_cit)/**/*.json`.
pub fn load_rules(root: &Path) -> Vec<Rule> {
    let assets_dir = root.join("assets");
    let Ok(namespaces) = fs::read_dir(&assets_dir) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in namespaces.flatten() {
        let ns_path = entry.path();
        if !ns_path.is_dir() {
            continue;
        }
        let Some(ns) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        for folder in ["variants-cit", "variants_cit"] {
            let dir = ns_path.join(folder);
            if dir.is_dir() {
                collect_json(&dir, &format!("assets/{ns}/{folder}"), &mut files);
            }
        }
    }
    files.sort();
    let mut rules = Vec::new();
    for rel_path in files {
        let Ok(raw) = fs::read_to_string(root.join(&rel_path)) else {
            continue;
        };
        let cleaned = strip_json_comments(&raw);
        let Ok(val) = serde_json::from_str::<Value>(&cleaned) else {
            log::warn!("variants-cit: failed to parse {rel_path}");
            continue;
        };
        parse_module(root, &rel_path, &val, &mut rules);
    }
    rules
}

fn collect_json(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let rel = format!("{prefix}/{name}");
        if path.is_dir() {
            collect_json(&path, &rel, out);
        } else if name.ends_with(".json") {
            out.push(rel);
        }
    }
}

/// Strip `//` line comments and `/* ... */` block comments outside JSON strings.
fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            out.push(b as char);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            out.push(b as char);
            i += 1;
        }
    }
    out
}

fn parse_items(val: &Value) -> Vec<String> {
    let raw = val.get("items").or_else(|| val.get("item"));
    match raw {
        Some(Value::String(s)) => vec![namespaced(s.trim())],
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| namespaced(s.trim())))
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn module_namespace(rel_path: &str) -> &str {
    rel_path
        .strip_prefix("assets/")
        .and_then(|s| s.split('/').next())
        .unwrap_or("minecraft")
}

/// Resolve a `modelId` (plus optional `modelPrefix`) to `(model_resource, texture_resource)`.
fn resolve_asset(
    root: &Path,
    default_ns: &str,
    prefix: &str,
    model_id: &str,
) -> (Option<String>, Option<String>) {
    let (explicit_ns, raw_id) = match model_id.trim().split_once(':') {
        Some((ns, p)) => (Some(ns), p.to_owned()),
        None => (None, format!("{prefix}{}", model_id.trim())),
    };
    let stem = raw_id
        .trim_start_matches('/')
        .trim_end_matches(".json")
        .trim_end_matches(".png");

    let namespaces: Vec<&str> = match explicit_ns {
        Some(ns) => vec![ns],
        None if default_ns == "minecraft" => vec!["minecraft"],
        None => vec!["minecraft", default_ns],
    };

    for ns in &namespaces {
        for c in [
            format!("assets/{ns}/models/item/{stem}.json"),
            format!("assets/{ns}/models/{stem}.json"),
        ] {
            if root.join(&c).is_file() {
                return (Some(c), None);
            }
        }
    }
    for ns in &namespaces {
        for c in [
            format!("assets/{ns}/textures/item/{stem}.png"),
            format!("assets/{ns}/textures/{stem}.png"),
        ] {
            if root.join(&c).is_file() {
                return (None, Some(c));
            }
        }
    }
    (None, None)
}

fn base_rule(path: String, items: Vec<String>, model: Option<String>, texture: Option<String>) -> Rule {
    Rule {
        path,
        kind: Kind::Item,
        weight: 100,
        items,
        stack_size: None,
        damage: None,
        hand: Hand::Any,
        enchantments: Vec::new(),
        enchantment_levels: None,
        components: Vec::new(),
        texture,
        textures: Vec::new(),
        model,
        models: Vec::new(),
        glint: Glint::default(),
    }
}

fn parse_module(root: &Path, rel_path: &str, val: &Value, out: &mut Vec<Rule>) {
    let items = parse_items(val);
    if items.is_empty() {
        return;
    }
    let default_ns = module_namespace(rel_path);
    let prefix = val
        .get("modelPrefix")
        .and_then(Value::as_str)
        .unwrap_or("");
    let context = val
        .get("context")
        .or_else(|| val.get("hook"))
        .and_then(Value::as_str)
        .unwrap_or("item");
    let mod_type = val.get("type").and_then(Value::as_str).unwrap_or("");
    let params = val.get("parameters").unwrap_or(&Value::Null);
    let start = out.len();

    match (context, mod_type) {
        (_, "predicates") => {
            parse_predicates(root, rel_path, default_ns, prefix, &items, params, out);
        }
        (_, "stored_enchantment" | "stored_entchantment" | "enchantment") => {
            parse_enchantment_module(root, rel_path, default_ns, prefix, &items, params, out);
        }
        (_, "component_data") => {
            parse_component_data_module(root, rel_path, default_ns, prefix, &items, params, out);
        }
        ("equippable", "durability") => {
            parse_equippable_durability(root, rel_path, default_ns, prefix, &items, params, out);
        }
        (_, "durability") => {
            parse_item_durability(root, rel_path, default_ns, prefix, &items, params, out);
        }
        _ => {}
    }

    let prio_bonus = -val
        .get("priority")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .clamp(-1000, 1000) as i32
        * 10;
    let top_pre = val.get("precondition").and_then(Value::as_object);
    for rule in &mut out[start..] {
        rule.weight = rule.weight.saturating_add(prio_bonus);
        if let Some(pre) = top_pre {
            apply_precondition(pre, rule);
        }
    }
}

fn parse_range(v: &Value) -> Option<RangeList> {
    if let Some(n) = v.as_i64() {
        let n = i32::try_from(n).ok()?;
        return Some(RangeList(vec![(n, n)]));
    }
    let obj = v.as_object()?;
    if let Some(eq) = obj.get("equals").and_then(Value::as_i64) {
        let n = i32::try_from(eq).ok()?;
        return Some(RangeList(vec![(n, n)]));
    }
    let mut lo = i32::MIN;
    let mut hi = i32::MAX;
    if let Some(ge) = obj.get("greater_or_equals").and_then(Value::as_i64) {
        lo = lo.max(i32::try_from(ge).ok()?);
    }
    if let Some(gt) = obj.get("greater").and_then(Value::as_i64) {
        lo = lo.max(i32::try_from(gt).ok()?.saturating_add(1));
    }
    if let Some(le) = obj.get("less_or_equals").and_then(Value::as_i64) {
        hi = hi.min(i32::try_from(le).ok()?);
    }
    if let Some(lt) = obj.get("less").and_then(Value::as_i64) {
        hi = hi.min(i32::try_from(lt).ok()?.saturating_sub(1));
    }
    if lo == i32::MIN && hi == i32::MAX {
        return None;
    }
    Some(RangeList(vec![(lo, hi)]))
}

fn apply_precondition(pre: &serde_json::Map<String, Value>, rule: &mut Rule) {
    for (k, v) in pre {
        if let Some(ench) = k
            .strip_prefix("enchantments.")
            .or_else(|| k.strip_prefix("stored_enchantments."))
        {
            rule.enchantments.push(namespaced(ench));
            if let Some(r) = parse_range(v) {
                rule.enchantment_levels = Some(r);
            }
        } else if k == "damage" {
            if let Some(ranges) = parse_range(v) {
                rule.damage = Some(Damage {
                    ranges,
                    percent: false,
                    mask: None,
                });
            }
        } else if k == "stack_size" || k == "count" {
            rule.stack_size = parse_range(v);
        } else if k == "display_name" || k == "custom_name" {
            if let Some(ct) = name_component_test(v) {
                rule.components.push(ct);
            }
        } else {
            let comp = k.strip_prefix("components.").unwrap_or(k);
            let mut segs = comp.split('.');
            if let Some(first) = segs.next() {
                let path: Vec<String> = segs.map(str::to_owned).collect();
                if let Some(vt) = value_test_from_json(v) {
                    rule.components.push(ComponentTest {
                        source: Source::Component(namespaced(first)),
                        path,
                        value: vt,
                        negate: false,
                    });
                }
            }
        }
    }
}

fn parse_predicates(
    root: &Path,
    rel_path: &str,
    default_ns: &str,
    prefix: &str,
    items: &[String],
    params: &Value,
    out: &mut Vec<Rule>,
) {
    let Some(preds) = params.get("predicates").and_then(Value::as_array) else {
        return;
    };
    for (idx, entry) in preds.iter().enumerate() {
        let Some(model_id) = entry.get("modelId").and_then(Value::as_str) else {
            continue;
        };
        let (model, texture) = resolve_asset(root, default_ns, prefix, model_id);
        if model.is_none() && texture.is_none() {
            continue;
        }
        let mut rule = base_rule(
            format!("{rel_path}#{idx:04}"),
            items.to_vec(),
            model,
            texture,
        );
        if let Some(pre) = entry.get("precondition").and_then(Value::as_object) {
            apply_precondition(pre, &mut rule);
        }
        out.push(rule);
    }
}

fn name_component_test(v: &Value) -> Option<ComponentTest> {
    let vt = if let Some(s) = v.as_str() {
        ValueTest::Text(Name::parse(s)?)
    } else if let Some(obj) = v.as_object() {
        if let Some(re) = obj.get("regex").and_then(Value::as_str) {
            ValueTest::Text(Name::parse(&format!("iregex:{re}"))?)
        } else if let Some(pat) = obj.get("pattern").and_then(Value::as_str) {
            ValueTest::Text(Name::parse(&format!("ipattern:{pat}"))?)
        } else if let Some(eq) = obj.get("equals").and_then(Value::as_str) {
            ValueTest::Text(Name::Exact(eq.to_owned()))
        } else {
            return None;
        }
    } else {
        return None;
    };
    Some(ComponentTest {
        source: Source::Component("minecraft:custom_name".to_owned()),
        path: Vec::new(),
        value: vt,
        negate: false,
    })
}

fn value_test_from_json(v: &Value) -> Option<ValueTest> {
    if let Some(r) = parse_range(v) {
        return Some(ValueTest::Range(r));
    }
    if let Some(s) = v.as_str() {
        return Some(ValueTest::Literal(Literal {
            text: s.to_owned(),
            int: s.parse().ok(),
            float: s.parse().ok(),
        }));
    }
    if let Some(b) = v.as_bool() {
        return Some(ValueTest::Literal(Literal {
            text: b.to_string(),
            int: None,
            float: None,
        }));
    }
    None
}

/// Discover all variant `(stem, model_opt, tex_opt)` under `modelPrefix` (preferring models over textures).
fn discover_variants(
    root: &Path,
    default_ns: &str,
    prefix: &str,
) -> Vec<(String, Option<String>, Option<String>)> {
    let (ns, sub) = match prefix.split_once(':') {
        Some((ns, p)) => (ns, p.trim_start_matches('/')),
        None => (default_ns, prefix.trim_start_matches('/')),
    };
    let mut map: BTreeMap<String, (Option<String>, Option<String>)> = BTreeMap::new();
    let tex_dir = root.join(format!("assets/{ns}/textures/item/{sub}"));
    if let Ok(entries) = fs::read_dir(&tex_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file()
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                && p.extension().is_some_and(|x| x == "png")
            {
                let rel = format!("assets/{ns}/textures/item/{sub}{stem}.png");
                map.entry(stem.to_owned()).or_default().1 = Some(rel);
            }
        }
    }
    let model_dir = root.join(format!("assets/{ns}/models/item/{sub}"));
    if let Ok(entries) = fs::read_dir(&model_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file()
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                && p.extension().is_some_and(|x| x == "json")
            {
                let rel = format!("assets/{ns}/models/item/{sub}{stem}.json");
                map.entry(stem.to_owned()).or_default().0 = Some(rel);
            }
        }
    }
    map.into_iter()
        .map(|(stem, (m, t))| {
            let tex = if m.is_some() { None } else { t };
            (stem, m, tex)
        })
        .collect()
}

fn parse_enchantment_module(
    root: &Path,
    rel_path: &str,
    default_ns: &str,
    prefix: &str,
    items: &[String],
    params: &Value,
    out: &mut Vec<Rule>,
) {
    let sep = params.get("levelSeparator").and_then(Value::as_str);
    let variants = discover_variants(root, default_ns, prefix);
    for (idx, (stem, model, texture)) in variants.into_iter().enumerate() {
        let (ench, level) = if let Some(sep) = sep
            && let Some((left, right)) = stem.rsplit_once(sep)
            && let Ok(lvl) = right.parse::<i32>()
        {
            (left, Some(lvl))
        } else {
            (stem.as_str(), None)
        };
        let mut rule = base_rule(
            format!("{rel_path}#{idx:04}"),
            items.to_vec(),
            model,
            texture,
        );
        rule.enchantments.push(namespaced(ench));
        if let Some(lvl) = level {
            rule.enchantment_levels = Some(RangeList(vec![(lvl, lvl)]));
            // Specific-level rules beat generic enchantment rules.
            rule.weight = 110;
        }
        out.push(rule);
    }
}

fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn parse_component_data_module(
    root: &Path,
    rel_path: &str,
    default_ns: &str,
    prefix: &str,
    items: &[String],
    params: &Value,
    out: &mut Vec<Rule>,
) {
    let prop = params.get("property").and_then(Value::as_str).unwrap_or("");
    let comp_ty = params
        .get("componentType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let variants = discover_variants(root, default_ns, prefix);
    for (idx, (stem, model, texture)) in variants.into_iter().enumerate() {
        let mut rule = base_rule(
            format!("{rel_path}#{idx:04}"),
            items.to_vec(),
            model,
            texture,
        );
        if prop == "display_name"
            || matches!(
                comp_ty,
                "custom_name" | "minecraft:custom_name" | "item_name" | "minecraft:item_name"
            )
        {
            let words: Vec<String> = stem
                .split('_')
                .filter(|w| !w.is_empty())
                .map(regex_escape)
                .collect();
            if words.is_empty() {
                continue;
            }
            let pattern = format!("iregex:.*{}.*", words.join("[_ ]+"));
            let Some(name) = Name::parse(&pattern) else {
                continue;
            };
            rule.components.push(ComponentTest {
                source: Source::Component("minecraft:custom_name".to_owned()),
                path: Vec::new(),
                value: ValueTest::Text(name),
                negate: false,
            });
            out.push(rule);
        } else if !comp_ty.is_empty() {
            let path: Vec<String> = params
                .get("nbtPath")
                .and_then(Value::as_str)
                .unwrap_or("")
                .split('.')
                .map(|s| s.trim_matches(|c| c == '[' || c == ']'))
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            rule.components.push(ComponentTest {
                source: Source::Component(namespaced(comp_ty)),
                path,
                value: ValueTest::Literal(Literal {
                    text: namespaced(&stem),
                    int: stem.parse().ok(),
                    float: stem.parse().ok(),
                }),
                negate: false,
            });
            out.push(rule);
        }
    }
}

fn armor_materials(items: &[String]) -> Vec<String> {
    let mut mats = Vec::new();
    for item in items {
        let name = item.rsplit_once(':').map_or(item.as_str(), |(_, p)| p);
        let mat = name
            .strip_suffix("_helmet")
            .or_else(|| name.strip_suffix("_chestplate"))
            .or_else(|| name.strip_suffix("_leggings"))
            .or_else(|| name.strip_suffix("_boots"));
        let Some(mat) = mat else {
            continue;
        };
        let normalized = match mat {
            "golden" => "gold",
            other => other,
        };
        if !mats.iter().any(|m| m == normalized) {
            mats.push(normalized.to_owned());
        }
    }
    mats
}

fn resolve_equipment_layer_png(root: &Path, layer_tex: &str, folder: &str) -> Option<String> {
    let (ns, name) = match layer_tex.trim().split_once(':') {
        Some((ns, n)) => (ns, n),
        None => ("minecraft", layer_tex.trim()),
    };
    let rel = format!("assets/{ns}/textures/entity/equipment/{folder}/{name}.png");
    root.join(&rel).is_file().then_some(rel)
}

fn durability_damage_ranges(thresholds: &[u32], scale: f64) -> Vec<(i32, i32)> {
    thresholds
        .iter()
        .enumerate()
        .map(|(idx, &threshold)| {
            let lo = ((1.0 - (f64::from(threshold) / scale)) * 100.0)
                .round()
                .clamp(0.0, 100.0) as i32;
            let hi = if idx == 0 {
                100
            } else {
                let prev = thresholds[idx - 1];
                let prev_pct = ((1.0 - (f64::from(prev) / scale)) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as i32;
                (prev_pct - 1).max(lo)
            };
            (lo, hi)
        })
        .collect()
}

fn parse_equippable_durability(
    root: &Path,
    rel_path: &str,
    default_ns: &str,
    prefix: &str,
    items: &[String],
    params: &Value,
    out: &mut Vec<Rule>,
) {
    let materials = armor_materials(items);
    if materials.is_empty() {
        return;
    }
    let scale = params
        .get("scale")
        .and_then(Value::as_f64)
        .unwrap_or(100.0)
        .max(1.0);
    let (explicit_ns, raw_prefix) = match prefix.split_once(':') {
        Some((ns, p)) => (Some(ns), p.trim_start_matches('/')),
        None => (None, prefix.trim_start_matches('/')),
    };
    let namespaces: Vec<&str> = match explicit_ns {
        Some(ns) => vec![ns],
        None if default_ns == "minecraft" => vec!["minecraft"],
        None => vec!["minecraft", default_ns],
    };

    let (sub_dir, file_prefix) = match raw_prefix.rsplit_once('/') {
        Some((d, p)) => (format!("{d}/"), p),
        None => (String::new(), raw_prefix),
    };
    let mut found: BTreeMap<u32, std::path::PathBuf> = BTreeMap::new();
    for ns in namespaces {
        let eq_dir = root.join(format!("assets/{ns}/equipment/{sub_dir}"));
        let Ok(entries) = fs::read_dir(&eq_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() || path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(num_str) = stem.strip_prefix(file_prefix) else {
                continue;
            };
            if let Ok(n) = num_str.parse::<u32>() {
                found.entry(n).or_insert(path);
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    if found.is_empty() {
        return;
    }

    let entries: Vec<(u32, std::path::PathBuf)> = found.into_iter().collect();
    let thresholds: Vec<u32> = entries.iter().map(|(t, _)| *t).collect();
    let ranges = durability_damage_ranges(&thresholds, scale);

    for (idx, ((_threshold, eq_path), (lo, hi))) in
        entries.into_iter().zip(ranges).enumerate()
    {
        let Ok(raw) = fs::read_to_string(&eq_path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let hum_tex = val["layers"]["humanoid"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|l| l["texture"].as_str())
            .and_then(|t| resolve_equipment_layer_png(root, t, "humanoid"));
        let leg_tex = val["layers"]["humanoid_leggings"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|l| l["texture"].as_str())
            .and_then(|t| resolve_equipment_layer_png(root, t, "humanoid_leggings"));

        if hum_tex.is_none() && leg_tex.is_none() {
            continue;
        }

        let mut textures = Vec::new();
        for mat in &materials {
            if let Some(ref tex) = hum_tex {
                textures.push((format!("{mat}_layer_1"), tex.clone()));
            }
            if let Some(ref tex) = leg_tex {
                textures.push((format!("{mat}_layer_2"), tex.clone()));
            }
        }
        out.push(Rule {
            path: format!("{rel_path}#{idx:04}"),
            kind: Kind::Armor,
            weight: 100 + (thresholds.len() - idx) as i32,
            items: items.to_vec(),
            stack_size: None,
            damage: Some(Damage {
                ranges: RangeList(vec![(lo, hi)]),
                percent: true,
                mask: None,
            }),
            hand: Hand::Any,
            enchantments: Vec::new(),
            enchantment_levels: None,
            components: Vec::new(),
            texture: None,
            textures,
            model: None,
            models: Vec::new(),
            glint: Glint::default(),
        });
    }
}

fn parse_item_durability(
    root: &Path,
    rel_path: &str,
    default_ns: &str,
    prefix: &str,
    items: &[String],
    params: &Value,
    out: &mut Vec<Rule>,
) {
    let scale = params
        .get("scale")
        .and_then(Value::as_f64)
        .unwrap_or(100.0)
        .max(1.0);
    let (explicit_ns, raw_prefix) = match prefix.split_once(':') {
        Some((ns, p)) => (Some(ns), p.trim_start_matches('/')),
        None => (None, prefix.trim_start_matches('/')),
    };
    let namespaces: Vec<&str> = match explicit_ns {
        Some(ns) => vec![ns],
        None if default_ns == "minecraft" => vec!["minecraft"],
        None => vec!["minecraft", default_ns],
    };

    let (sub_dir, file_prefix) = match raw_prefix.rsplit_once('/') {
        Some((d, p)) => (format!("{d}/"), p),
        None => (String::new(), raw_prefix),
    };
    let mut found: BTreeMap<u32, (Option<String>, Option<String>)> = BTreeMap::new();
    for ns in namespaces {
        let model_dir = root.join(format!("assets/{ns}/models/item/{sub_dir}"));
        if let Ok(entries) = fs::read_dir(&model_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file()
                    && p.extension().is_some_and(|x| x == "json")
                    && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                    && let Some(num_str) = stem.strip_prefix(file_prefix)
                    && let Ok(n) = num_str.parse::<u32>()
                {
                    let rel = format!("assets/{ns}/models/item/{sub_dir}{stem}.json");
                    found.entry(n).or_default().0 = Some(rel);
                }
            }
        }
        let tex_dir = root.join(format!("assets/{ns}/textures/item/{sub_dir}"));
        if let Ok(entries) = fs::read_dir(&tex_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file()
                    && p.extension().is_some_and(|x| x == "png")
                    && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                    && let Some(num_str) = stem.strip_prefix(file_prefix)
                    && let Ok(n) = num_str.parse::<u32>()
                {
                    let rel = format!("assets/{ns}/textures/item/{sub_dir}{stem}.png");
                    found.entry(n).or_default().1 = Some(rel);
                }
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    if found.is_empty() {
        return;
    }

    let entries: Vec<(u32, (Option<String>, Option<String>))> = found.into_iter().collect();
    let thresholds: Vec<u32> = entries.iter().map(|(t, _)| *t).collect();
    let ranges = durability_damage_ranges(&thresholds, scale);

    for (idx, ((_threshold, (m, t)), (lo, hi))) in
        entries.into_iter().zip(ranges).enumerate()
    {
        let tex = if m.is_some() { None } else { t };
        let mut rule = base_rule(format!("{rel_path}#{idx:04}"), items.to_vec(), m, tex);
        rule.weight = 100 + (thresholds.len() - idx) as i32;
        rule.damage = Some(Damage {
            ranges: RangeList(vec![(lo, hi)]),
            percent: true,
            mask: None,
        });
        out.push(rule);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cit::CitRules;
    use horizon_items::items::ItemStack;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("horizon_variants_cit_{name}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_predicates_and_stored_enchantments() {
        let root = temp_root("pred_ench");
        let vcit = root.join("assets/minecraft/variants-cit");
        let tex_trident = root.join("assets/minecraft/textures/item");
        let tex_books = root.join("assets/minecraft/textures/item/book_cit");
        fs::create_dir_all(&vcit).unwrap();
        fs::create_dir_all(&tex_trident).unwrap();
        fs::create_dir_all(&tex_books).unwrap();
        fs::write(tex_trident.join("zeus_smite.png"), b"png").unwrap();
        fs::write(tex_books.join("unbreaking_lvl_2.png"), b"png").unwrap();

        fs::write(
            vcit.join("trident.json"),
            r#"{
                // comment
                "item": "trident",
                "type": "predicates",
                "parameters": {
                    "predicates": [
                        {
                            "modelId": "zeus_smite",
                            "precondition": {
                                "enchantments.channeling": { "greater_or_equals": 1 }
                            }
                        }
                    ]
                }
            }"#,
        )
        .unwrap();

        fs::write(
            vcit.join("books.json"),
            r#"{
                "items": "enchanted_book",
                "modelPrefix": "book_cit/",
                "type": "stored_entchantment",
                "parameters": { "levelSeparator": "_lvl_" }
            }"#,
        )
        .unwrap();

        let rules = load_rules(&root);
        assert_eq!(rules.len(), 2);

        let cit = CitRules::new(rules);
        let mut trident = ItemStack::new("minecraft:trident", 1);
        trident
            .data_mut()
            .enchantments
            .push(("minecraft:channeling".into(), 1));
        assert!(cit.select(Kind::Item, &trident, Hand::Main, 250).is_some());

        let mut book = ItemStack::new("minecraft:enchanted_book", 1);
        book.data_mut()
            .stored_enchantments
            .push(("minecraft:unbreaking".into(), 2));
        assert!(cit.select(Kind::Item, &book, Hand::Main, 0).is_some());

        let mut book_lvl1 = ItemStack::new("minecraft:enchanted_book", 1);
        book_lvl1
            .data_mut()
            .stored_enchantments
            .push(("minecraft:unbreaking".into(), 1));
        assert!(cit.select(Kind::Item, &book_lvl1, Hand::Main, 0).is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn loads_component_data_display_name() {
        let root = temp_root("comp_name");
        let vcit = root.join("assets/minecraft/variants-cit");
        let tex_swords = root.join("assets/minecraft/textures/item/named_swords");
        fs::create_dir_all(&vcit).unwrap();
        fs::create_dir_all(&tex_swords).unwrap();
        fs::write(tex_swords.join("steel_sword.png"), b"png").unwrap();

        fs::write(
            vcit.join("swords.json"),
            r#"{
                "items": "diamond_sword",
                "modelPrefix": "named_swords/",
                "type": "component_data",
                "parameters": { "property": "display_name" }
            }"#,
        )
        .unwrap();

        let rules = load_rules(&root);
        assert_eq!(rules.len(), 1);
        let cit = CitRules::new(rules);

        let mut sword = ItemStack::new("minecraft:diamond_sword", 1);
        sword.data_mut().custom_name = Some(horizon_world::nbt::Tag::String(
            "steev18's great Steel Sword".into(),
        ));
        assert!(cit.select(Kind::Item, &sword, Hand::Main, 1561).is_some());

        let plain = ItemStack::new("minecraft:diamond_sword", 1);
        assert!(cit.select(Kind::Item, &plain, Hand::Main, 1561).is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn loads_equippable_durability_rules() {
        let root = temp_root("eq_dur");
        let vcit = root.join("assets/t7cw9md/variants-cit/modules");
        let eq_dir = root.join("assets/minecraft/equipment");
        let hum_dir = root.join("assets/minecraft/textures/entity/equipment/humanoid");
        let leg_dir = root.join("assets/minecraft/textures/entity/equipment/humanoid_leggings");
        fs::create_dir_all(&vcit).unwrap();
        fs::create_dir_all(&eq_dir).unwrap();
        fs::create_dir_all(&hum_dir).unwrap();
        fs::create_dir_all(&leg_dir).unwrap();

        for tex in ["5aeazy", "3lbx46", "netherite"] {
            fs::write(hum_dir.join(format!("{tex}.png")), b"png").unwrap();
            fs::write(leg_dir.join(format!("{tex}.png")), b"png").unwrap();
        }
        fs::write(
            eq_dir.join("xnyc869.json"),
            r#"{"layers":{"humanoid":[{"texture":"minecraft:5aeazy"}],"humanoid_leggings":[{"texture":"minecraft:5aeazy"}]}}"#,
        )
        .unwrap();
        fs::write(
            eq_dir.join("xnyc879.json"),
            r#"{"layers":{"humanoid":[{"texture":"minecraft:3lbx46"}],"humanoid_leggings":[{"texture":"minecraft:3lbx46"}]}}"#,
        )
        .unwrap();
        fs::write(
            eq_dir.join("xnyc8100.json"),
            r#"{"layers":{"humanoid":[{"texture":"minecraft:netherite"}],"humanoid_leggings":[{"texture":"minecraft:netherite"}]}}"#,
        )
        .unwrap();
        fs::write(
            vcit.join("s6o316.json"),
            r#"{"context":"equippable","type":"durability","items":["minecraft:netherite_chestplate","minecraft:netherite_leggings"],"modelPrefix":"xnyc8","parameters":{"scale":100}}"#,
        )
        .unwrap();

        let rules = load_rules(&root);
        assert_eq!(rules.len(), 3);
        let sprites = crate::cit_armor::armor_sprites(&rules);
        assert!(sprites.contains("minecraft:entity/equipment/humanoid/5aeazy"));
        assert!(sprites.contains("minecraft:entity/equipment/humanoid/3lbx46"));

        let cit = CitRules::new(rules);
        let mut chest_75 = ItemStack::new("minecraft:netherite_chestplate", 1);
        chest_75.damage = 148; // ~25% damage = 75% durability on 592 max_damage
        let idx75 = cit.select(Kind::Armor, &chest_75, Hand::Main, 592).unwrap();
        assert_eq!(
            crate::cit_armor::layer_sprite(&cit.rules[idx75], "minecraft:netherite", false, false)
                .as_deref(),
            Some("entity/equipment/humanoid/3lbx46")
        );

        let mut chest_66 = ItemStack::new("minecraft:netherite_chestplate", 1);
        chest_66.damage = 201; // ~34% damage = 66% durability
        let idx66 = cit.select(Kind::Armor, &chest_66, Hand::Main, 592).unwrap();
        assert_eq!(
            crate::cit_armor::layer_sprite(&cit.rules[idx66], "minecraft:netherite", false, false)
                .as_deref(),
            Some("entity/equipment/humanoid/5aeazy")
        );

        let mut chest_95 = ItemStack::new("minecraft:netherite_chestplate", 1);
        chest_95.damage = 30; // ~5% damage = 95% durability
        let idx95 = cit.select(Kind::Armor, &chest_95, Hand::Main, 592).unwrap();
        assert_eq!(
            crate::cit_armor::layer_sprite(&cit.rules[idx95], "minecraft:netherite", false, false)
                .as_deref(),
            Some("entity/equipment/humanoid/netherite")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn loads_hook_equippable_and_nested_item_durability_with_precondition_and_priority() {
        let root = temp_root("hook_p5");
        let vcit = root.join("assets/mega/variants-cit/modules");
        let eq_dir = root.join("assets/minecraft/equipment");
        let hum_dir = root.join("assets/minecraft/textures/entity/equipment/humanoid");
        let leg_dir = root.join("assets/minecraft/textures/entity/equipment/humanoid_leggings");
        let inv_p5 = root.join("assets/minecraft/models/item/armor/p5");
        let inv_norm = root.join("assets/minecraft/models/item/armor/normal");
        fs::create_dir_all(&vcit).unwrap();
        fs::create_dir_all(&eq_dir).unwrap();
        fs::create_dir_all(&hum_dir).unwrap();
        fs::create_dir_all(&leg_dir).unwrap();
        fs::create_dir_all(&inv_p5).unwrap();
        fs::create_dir_all(&inv_norm).unwrap();

        fs::write(hum_dir.join("netherite_p5_dur_100.png"), b"png").unwrap();
        fs::write(leg_dir.join("netherite_p5_dur_100.png"), b"png").unwrap();
        fs::write(hum_dir.join("netherite_dur_100.png"), b"png").unwrap();
        fs::write(leg_dir.join("netherite_dur_100.png"), b"png").unwrap();
        fs::write(
            eq_dir.join("netherite_p5_dur_100.json"),
            r#"{"layers":{"humanoid":[{"texture":"minecraft:netherite_p5_dur_100"}],"humanoid_leggings":[{"texture":"minecraft:netherite_p5_dur_100"}]}}"#,
        )
        .unwrap();
        fs::write(
            eq_dir.join("netherite_dur_100.json"),
            r#"{"layers":{"humanoid":[{"texture":"minecraft:netherite_dur_100"}],"humanoid_leggings":[{"texture":"minecraft:netherite_dur_100"}]}}"#,
        )
        .unwrap();
        fs::write(inv_p5.join("netherite_chestplate_dur_100.json"), r#"{"parent":"minecraft:item/generated"}"#).unwrap();
        fs::write(inv_norm.join("netherite_chestplate_dur_100.json"), r#"{"parent":"minecraft:item/generated"}"#).unwrap();

        fs::write(
            vcit.join("armor_netherite_p5_3d.json"),
            r#"{
                "type": "durability",
                "priority": -10,
                "items": ["minecraft:netherite_chestplate"],
                "precondition": { "enchantments.minecraft:protection": { "greater_or_equals": 5 } },
                "modelPrefix": "netherite_p5_dur_",
                "parameters": { "scale": 100 },
                "hook": "equippable"
            }"#,
        )
        .unwrap();
        fs::write(
            vcit.join("armor_netherite_3d.json"),
            r#"{
                "type": "durability",
                "priority": 10,
                "items": ["minecraft:netherite_chestplate"],
                "modelPrefix": "netherite_dur_",
                "parameters": { "scale": 100 },
                "hook": "equippable"
            }"#,
        )
        .unwrap();
        fs::write(
            vcit.join("armor_netherite_p5_chestplate_inv.json"),
            r#"{
                "type": "durability",
                "priority": -10,
                "items": ["minecraft:netherite_chestplate"],
                "precondition": { "enchantments.minecraft:protection": { "greater_or_equals": 5 } },
                "modelPrefix": "armor/p5/netherite_chestplate_dur_",
                "parameters": { "scale": 100 },
                "hook": "item_model"
            }"#,
        )
        .unwrap();

        let mut rules = load_rules(&root);
        rules.sort_by(Rule::priority);
        assert_eq!(rules.len(), 3);
        let cit = CitRules::new(rules);

        let mut chest_p5 = ItemStack::new("minecraft:netherite_chestplate", 1);
        chest_p5
            .data_mut()
            .enchantments
            .push(("minecraft:protection".into(), 5));

        let armor_idx = cit.select(Kind::Armor, &chest_p5, Hand::Main, 592).unwrap();
        assert_eq!(
            crate::cit_armor::layer_sprite(&cit.rules[armor_idx], "minecraft:netherite", false, false)
                .as_deref(),
            Some("entity/equipment/humanoid/netherite_p5_dur_100")
        );

        let item_idx = cit.select(Kind::Item, &chest_p5, Hand::Main, 592).unwrap();
        assert_eq!(
            cit.rules[item_idx].model.as_deref(),
            Some("assets/minecraft/models/item/armor/p5/netherite_chestplate_dur_100.json")
        );

        let mut chest_p4 = ItemStack::new("minecraft:netherite_chestplate", 1);
        chest_p4
            .data_mut()
            .enchantments
            .push(("minecraft:protection".into(), 4));
        let norm_idx = cit.select(Kind::Armor, &chest_p4, Hand::Main, 592).unwrap();
        assert_eq!(
            crate::cit_armor::layer_sprite(&cit.rules[norm_idx], "minecraft:netherite", false, false)
                .as_deref(),
            Some("entity/equipment/humanoid/netherite_dur_100")
        );
        assert!(cit.select(Kind::Item, &chest_p4, Hand::Main, 592).is_none());

        let _ = fs::remove_dir_all(&root);
    }
}
