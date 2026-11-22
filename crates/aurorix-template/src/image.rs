use crate::args::FlatArgs;
use crate::error::{TemplateError, TemplateResult};

pub const IMAGE_FUNC: &str = "image";

pub const IMAGE_AUTO: u32 = 0;

pub const IMAGE_ALT: &str = "图片";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageCall {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

pub fn is_image_call(tag: &str) -> bool {
    image_call_body(tag).is_some()
}

fn image_call_body(tag: &str) -> Option<&str> {
    if tag == IMAGE_FUNC {
        return Some("");
    }
    let rest = tag.strip_prefix(IMAGE_FUNC)?;
    let next = rest.chars().next()?;
    if !next.is_whitespace() {
        return None;
    }
    Some(rest.trim())
}

pub fn parse_image_call(tag: &str) -> TemplateResult<ImageCall> {
    let Some(body) = image_call_body(tag) else {
        return Err(TemplateError::NotImageCall(tag.to_string()));
    };
    let parts: Vec<&str> = body.split_whitespace().collect();
    if parts.is_empty() {
        return Err(TemplateError::ImageMissingUrl);
    }
    if parts.len() > 3 {
        return Err(TemplateError::ImageArgCount);
    }
    let url = parts[0].trim();
    if url.is_empty() || !is_remote_url(url) {
        return Err(TemplateError::ImageBadUrl(url.to_string()));
    }
    let width = match parts.get(1) {
        Some(text) => parse_size(text)?,
        None => IMAGE_AUTO,
    };
    let height = match parts.get(2) {
        Some(text) => parse_size(text)?,
        None => IMAGE_AUTO,
    };
    if (width == IMAGE_AUTO) != (height == IMAGE_AUTO) {
        return Err(TemplateError::ImageHalfSize);
    }
    Ok(ImageCall {
        url: url.to_string(),
        width,
        height,
    })
}

fn is_remote_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn parse_size(text: &str) -> TemplateResult<u32> {
    let digits = text.trim();
    let digits = digits.strip_suffix("px").unwrap_or(digits);
    match digits.trim().parse::<u32>() {
        Ok(value) => Ok(value),
        Err(_) => Err(TemplateError::ImageBadSize(text.to_string())),
    }
}

pub fn render_image(tag: &str, _flat: &FlatArgs) -> TemplateResult<String> {
    let call = parse_image_call(tag)?;
    Ok(image_markdown(call.url.as_str(), call.width, call.height))
}

pub fn image_markdown(url: &str, width: u32, height: u32) -> String {
    let url = escape_link_destination(url);
    if width > IMAGE_AUTO && height > IMAGE_AUTO {
        return format!("![{IMAGE_ALT} #{width}px #{height}px]({url})");
    }
    format!("![{IMAGE_ALT}]({url})")
}

pub fn escape_link_destination(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for ch in url.chars() {
        match ch {
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            ' ' => out.push_str("%20"),
            '\t' | '\n' | '\r' => {}
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn flat() -> FlatArgs {
        BTreeMap::new()
    }

    #[test]
    fn case_image_renders_auto_size() {
        let out = render_image("image https://example.com/a.png", &flat()).expect("必须渲染");
        assert_eq!(out, "![图片](https://example.com/a.png)");
    }

    #[test]
    fn case_image_accepts_explicit_size() {
        let out = render_image("image https://example.com/a.png 320 180", &flat()).expect("必须渲染");
        assert_eq!(out, "![图片 #320px #180px](https://example.com/a.png)");
        let px = render_image("image https://example.com/a.png 320px 180px", &flat())
            .expect("必须渲染");
        assert_eq!(px, "![图片 #320px #180px](https://example.com/a.png)");
    }

    #[test]
    fn case_image_rejects_half_size() {
        assert_eq!(
            render_image("image https://example.com/a.png 320", &flat()),
            Err(TemplateError::ImageHalfSize)
        );
    }

    #[test]
    fn case_image_escapes_link_breaks() {
        let out = render_image("image https://example.com/a(1).png", &flat()).expect("必须渲染");
        assert_eq!(out, "![图片](https://example.com/a%281%29.png)");
    }

    #[test]
    fn case_image_rejects_bad_input() {
        assert_eq!(
            render_image("image", &flat()),
            Err(TemplateError::ImageMissingUrl)
        );
        assert_eq!(
            render_image("image ftp://example.com/a.png", &flat()),
            Err(TemplateError::ImageBadUrl(
                String::from("ftp://example.com/a.png")
            ))
        );
        assert_eq!(
            render_image("image https://example.com/a.png 320 180 1", &flat()),
            Err(TemplateError::ImageArgCount)
        );
        assert_eq!(
            render_image("image https://example.com/a.png big", &flat()),
            Err(TemplateError::ImageBadSize(String::from("big")))
        );
        assert!(!is_image_call("images https://example.com/a.png"));
        assert!(is_image_call("image https://example.com/a.png"));
    }

    #[test]
    fn case_image_survives_engine_fill() {
        let template = "{{image https://example.com/a.png}}";
        let processed = crate::process_template(template);
        assert!(
            processed.args.is_empty(),
            "图片标签不该被当成参数名: {:?}",
            processed.args
        );
        let filled = crate::fill(template, &crate::args::Args::new()).expect("必须渲染");
        assert_eq!(filled, "![图片](https://example.com/a.png)");
        let mixed = crate::fill(
            "前言\n{{image https://example.com/a.png}}\n后记",
            &crate::args::Args::new(),
        )
        .expect("必须渲染");
        assert_eq!(mixed, "前言\n![图片](https://example.com/a.png)\n后记");
    }
}
