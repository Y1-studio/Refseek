//! Translate existing browser requests into typed, scoped native queries.
use crate::{library_api::ReadService, search::Query, util::*};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
fn strings(value: &Value) -> Res<Vec<String>> {
    if value.is_null() {
        return Ok(vec![]);
    }
    if let Some(s) = value.as_str() {
        return Ok(vec![s.into()]);
    }
    value
        .as_array()
        .ok_or("Expected a list")?
        .iter()
        .map(|v| v.as_str().map(str::to_string).ok_or("Expected text".into()))
        .collect()
}
fn scalar(value: &Value, default: f64) -> Res<f64> {
    if value.is_null() {
        return Ok(default);
    }
    value
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or("Invalid strength".into())
}
fn browser_query(value:&Value,negative_default:f64)->Res<Query>{
        let mut query = Query::default();
        query.ignore_useless_pages = match &value["ignore_useless_pages"] {
            Value::Null | Value::Bool(true) => true,
            Value::Bool(false) => false,
            Value::String(flag) if flag == "false" || flag == "0" => false,
            Value::String(flag) if flag == "true" || flag == "1" => true,
            _ => return Err("Ignore useless pages must be true or false".into()),
        };
        query.text = strings(&value["q"])?.join("\n");
        if let Some(wants) = value.get("wants") {
            let wants = strings(wants)?;
            if !wants.is_empty() {
                query.text = [query.text, wants.join("\n")]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
        query.negative = strings(&value["not"])?.join("\n");
        query.negative_weight = scalar(&value["not_weight"], negative_default)?;
        query.image_weight = scalar(&value["img_weight"], 0.5)?;
        query.ignore_weight = scalar(&value["neg_image_weight"], 1.)?;
        query.strength = scalar(&value["focus_strength"], 1.)?;
        query.roots = strings(&value["roots"])?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        query.excluded_roots = strings(&value["excluded_roots"])?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        query.included_pdfs = strings(&value["included_pdfs"])?.into_iter().map(PathBuf::from).collect();
        query.excluded_pdfs = strings(&value["excluded_pdfs"])?.into_iter().map(PathBuf::from).collect();
        query.scope_union = value["scope_union"] == true || value["scope_union"].as_str() == Some("true");
        query.only_folder = value["only_folder"].as_str().map(PathBuf::from);
        if !value["kind"].is_null() {
            query.kinds = strings(&value["kind"])?.into_iter().collect();
        }
        query.combine_max = value["combine"] == "max";
        query.image = value["path"].as_str().map(PathBuf::from);
        query.ignore_image = value["neg_image"]["path"].as_str().map(PathBuf::from);
        if !value["composition"].is_null() {
            query.composition =
                Some(serde_json::from_value(value["composition"].clone()).map_err(err)?);
        }
        query.aspect = match value["focus"].as_str().unwrap_or("similarity") {
            "original" => "similarity",
            v => v,
        }
        .into();
        query.method = match value["method"].as_str().unwrap_or("style_contrastive") {
            "style_contrastive" => "contrastive",
            "style_current" => "current",
            "style_original" | "baseline" => "baseline",
            v => v,
        }
        .into();
        query.pdf_picker = value["mode"] == "pdfs";
        if value["mode"] == "names" || query.pdf_picker {
            query.name_query = Some(
                value["name_query"]
                    .as_str()
                    .ok_or("Name query must be text")?
                    .into(),
            );
        }
    Ok(query)
}
fn browser_limit(value: &Value) -> u64 {
    let page_size = value["k"].as_u64().unwrap_or(24).clamp(1, 200);
    let pages = value["batch_pages"].as_u64().unwrap_or(1).clamp(1, 4);
    page_size * pages
}
pub fn bridge_search(value:&Value)->Res<Value>{
    let mut query=browser_query(value,1.)?;
    if value["method"]=="style_original"{query.aspect="similarity".into();}
    if value["kind"].as_array().is_none_or(Vec::is_empty){
        query.kinds=["image","text","document","audio","video"].into_iter().map(String::from).collect();
    }
    let mut query=serde_json::to_value(query).map_err(err)?;
    // Stable order across requests lets the native pager reuse the same ranking.
    if let Some(kinds)=query["kinds"].as_array_mut(){kinds.sort_by(|a,b|a.as_str().cmp(&b.as_str()));}
    Ok(json!({"query":query,"image_base64":value["base64"],"ignore_base64":value["neg_image"]["base64"],
        "limit":browser_limit(value),"offset":value["offset"].as_u64().or_else(||value["o"].as_u64()).unwrap_or(0),
        "allowed_roots":value["allowed_roots"],"expected_generation":value["expected_generation"],"content_level":crate::folder_labels::ContentLevel::from_request(value) as u8}))
}
pub fn search(
    value: Value,
    native: bool,
    roots: &[PathBuf],
    service: &ReadService,
    cancel: &AtomicBool,
) -> Res<Value> {
    let mut query: Query = if native {
        serde_json::from_value(value["query"].clone()).map_err(err)?
    } else {
        browser_query(&value,0.5)?
    };
    if query.roots.len() + query.excluded_roots.len() + query.included_pdfs.len() + query.excluded_pdfs.len() > 512
        || query.text.len() > 65536
        || query.negative.len() > 65536
        || query.name_query.as_ref().is_some_and(|q| q.len() > 65536)
    {
        return Err("Search controls exceed the public limit".into());
    }
    for path in query
        .roots
        .iter_mut()
        .chain(&mut query.excluded_roots)
        .chain(&mut query.included_pdfs)
        .chain(&mut query.excluded_pdfs)
        .chain(query.only_folder.iter_mut())
        .chain(query.image.iter_mut())
        .chain(query.ignore_image.iter_mut())
    {
        *path = crate::server_paths::scoped(path, roots)?;
    }
    if let Some(c) = &mut query.composition {
        for cue in c.positive.iter_mut().chain(&mut c.negative) {
            if let Some(path) = &mut cue.path {
                *path = crate::server_paths::scoped(path, roots)?;
            }
        }
    }
    if let Some(c) = &query.composition {
        c.validate()?;
    }
    let level = crate::folder_labels::ContentLevel::from_request(&value);
    let mut validated = 0;
    let mut normalize = |encoded: &str| -> Res<(Option<PathBuf>, Option<String>)> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Request cancelled".into());
        }
        validated += 1;
        if validated > 24 {
            return Err("Too many reference pictures".into());
        }
        let image = crate::public_upload::validate_cancellable(encoded, cancel)?;
        if let Some(path) =
            service.uploaded_reference_cancellable(&image.original_sha256, roots, level, cancel)?
        {
            return Ok((Some(path), None));
        }
        Ok((None, Some(image.base64)))
    };
    if let Some(c) = &mut query.composition {
        for cue in c.positive.iter_mut().chain(&mut c.negative) {
            if let Some(data) = cue.base64.take() {
                let (path, data) = normalize(&data)?;
                cue.path = path;
                cue.base64 = data;
            }
        }
    }
    let mut uploaded = None;
    let mut ignored = None;
    let input = if native {
        &value["image_base64"]
    } else {
        &value["base64"]
    };
    if !input.is_null() {
        let (path, data) = normalize(input.as_str().ok_or("Invalid picture")?)?;
        query.image = path;
        uploaded = data;
    }
    let input = if native {
        &value["ignore_base64"]
    } else {
        &value["neg_image"]["base64"]
    };
    if !input.is_null() {
        let (path, data) = normalize(input.as_str().ok_or("Invalid negative picture")?)?;
        query.ignore_image = path;
        ignored = data;
    }
    let limit = if native { value["limit"].as_u64().unwrap_or(24).clamp(1, 1000) } else { browser_limit(&value) };
    let offset = value["offset"].as_u64().unwrap_or(0);
    Ok(
        json!({"content_level":level as u8,"query":query,"allowed_roots":roots,"image_base64":uploaded,"ignore_base64":ignored,"limit":limit,"offset":offset,"expected_generation":value["expected_generation"]}),
    )
}
