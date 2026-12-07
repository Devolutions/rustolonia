//! Declarative style sheets (`IAvnApplication::apply_styles`): the JSON a
//! `rustolonia::StyleSheet` serializes to, turned into Avalonia XAML styles
//! for the core's style loader. Mirrors the managed host's parser: the same
//! targets, setters and the extra presenter style for interactive button
//! states.

use serde_json::Value as Json;
use std::fmt::Write;

/// Converts a style sheet's JSON into a `<Styles>` XAML document.
pub fn to_xaml(json: &str) -> Result<String, String> {
    let root: Json = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let rules = root["rules"]
        .as_array()
        .ok_or("StyleSheet JSON must contain a 'rules' array.")?;
    let mut out = String::from(
        r#"<Styles xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">"#,
    );
    for rule in rules {
        let target = rule["target"].as_str().filter(|t| !t.is_empty());
        let mut selector = target_selector(target)?;
        for class in rule["classes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
        {
            if !class.trim().is_empty() {
                let _ = write!(selector, ".{class}");
            }
        }
        let mut interactive = false;
        for pseudo in rule["pseudos"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
        {
            if pseudo.trim().is_empty() {
                continue;
            }
            let pseudo = pseudo.trim_start_matches(':');
            interactive |= matches!(pseudo, "pointerover" | "pressed" | "disabled");
            let _ = write!(selector, ":{pseudo}");
        }
        let mut setters = String::new();
        let mut presenter = String::new();
        for setter in rule["setters"].as_array().into_iter().flatten() {
            let prop = setter["prop"]
                .as_str()
                .ok_or("Style setter missing 'prop'.")?;
            let (name, value) = setter_value(prop, &setter["value"])?;
            let element = setter_xaml(name, &value);
            if matches!(
                prop,
                "background" | "foreground" | "borderBrush" | "borderThickness" | "cornerRadius"
            ) {
                presenter.push_str(&element);
            }
            setters.push_str(&element);
        }
        let _ = write!(
            out,
            r#"<Style Selector="{}">{setters}</Style>"#,
            escape(&selector)
        );
        let button = matches!(
            target,
            Some("Button" | "RepeatButton" | "ToggleButton" | "DropDownButton")
        );
        if button && interactive && !presenter.is_empty() {
            let _ = write!(
                out,
                r#"<Style Selector="{} /template/ ContentPresenter#PART_ContentPresenter">{presenter}</Style>"#,
                escape(&selector)
            );
        }
    }
    out.push_str("</Styles>");
    Ok(out)
}

fn target_selector(target: Option<&str>) -> Result<String, String> {
    Ok(match target {
        None | Some("Control") => ":is(Control)".into(),
        Some("Panel") => ":is(Panel)".into(),
        Some("TemplatedControl") => ":is(TemplatedControl)".into(),
        Some("Window") => ":is(Window)".into(),
        Some(
            t @ ("Button"
            | "RepeatButton"
            | "DropDownButton"
            | "SplitButton"
            | "ToggleButton"
            | "CheckBox"
            | "RadioButton"
            | "ToggleSwitch"
            | "Border"
            | "TextBlock"
            | "AccessText"
            | "SelectableTextBlock"
            | "TextBox"
            | "MaskedTextBox"
            | "ComboBox"
            | "ComboBoxItem"
            | "ListBox"
            | "ListBoxItem"
            | "TabControl"
            | "TabItem"
            | "TreeView"
            | "TreeViewItem"
            | "Expander"
            | "MenuItem"
            | "Slider"
            | "ProgressBar"
            | "NumericUpDown"
            | "ScrollViewer"
            | "StackPanel"
            | "Grid"
            | "DockPanel"
            | "WrapPanel"),
        ) => t.into(),
        Some(t) => return Err(format!("Unsupported style target type '{t}'.")),
    })
}

/// A setter value: an attribute string, or a property-element body.
enum SetterValue {
    Text(String),
    Element(String),
}

fn setter_xaml(name: &str, value: &SetterValue) -> String {
    match value {
        SetterValue::Text(t) => format!(r#"<Setter Property="{name}" Value="{}"/>"#, escape(t)),
        SetterValue::Element(e) => {
            format!(r#"<Setter Property="{name}"><Setter.Value>{e}</Setter.Value></Setter>"#)
        }
    }
}

fn setter_value(prop: &str, v: &Json) -> Result<(&'static str, SetterValue), String> {
    let number = || {
        v.as_f64()
            .map(fmt)
            .ok_or_else(|| format!("Style setter '{prop}' requires a number."))
    };
    Ok(match prop {
        "background" => ("Background", paint(v)?),
        "foreground" => ("Foreground", paint(v)?),
        "borderBrush" => ("BorderBrush", paint(v)?),
        "borderThickness" => ("BorderThickness", SetterValue::Text(quad(v)?)),
        "cornerRadius" => ("CornerRadius", SetterValue::Text(quad(v)?)),
        "padding" => ("Padding", SetterValue::Text(quad(v)?)),
        "margin" => ("Margin", SetterValue::Text(quad(v)?)),
        "opacity" => ("Opacity", SetterValue::Text(number()?)),
        "fontSize" => ("FontSize", SetterValue::Text(number()?)),
        "fontWeight" => ("FontWeight", SetterValue::Text(number()?)),
        "fontFamily" => (
            "FontFamily",
            SetterValue::Text(
                v.as_str()
                    .ok_or("Style setter 'fontFamily' requires a string.")?
                    .to_string(),
            ),
        ),
        "flowDirection" => (
            "FlowDirection",
            SetterValue::Text(
                if v.as_i64() == Some(1) {
                    "RightToLeft"
                } else {
                    "LeftToRight"
                }
                .into(),
            ),
        ),
        "boxShadow" => (
            "BoxShadow",
            SetterValue::Text(v.as_str().unwrap_or_default().to_string()),
        ),
        "width" => ("Width", SetterValue::Text(number()?)),
        "height" => ("Height", SetterValue::Text(number()?)),
        "minWidth" => ("MinWidth", SetterValue::Text(number()?)),
        "minHeight" => ("MinHeight", SetterValue::Text(number()?)),
        "maxWidth" => ("MaxWidth", SetterValue::Text(number()?)),
        "maxHeight" => ("MaxHeight", SetterValue::Text(number()?)),
        other => return Err(format!("Unsupported style property '{other}'.")),
    })
}

fn fmt(d: f64) -> String {
    rustolonia_core::value::format_double(d)
}

fn quad(v: &Json) -> Result<String, String> {
    let a = v
        .as_array()
        .filter(|a| a.len() == 4)
        .ok_or("expected four numbers")?;
    Ok(a.iter()
        .map(|n| fmt(n.as_f64().unwrap_or(0.0)))
        .collect::<Vec<_>>()
        .join(","))
}

fn color(argb: u64) -> String {
    format!("#{:08X}", argb as u32)
}

fn rel_point(v: &Json) -> String {
    let x = v[0].as_f64().unwrap_or(0.0);
    let y = v[1].as_f64().unwrap_or(0.0);
    if v[2].as_i64() == Some(1) {
        format!("{},{}", fmt(x), fmt(y))
    } else {
        format!("{}%,{}%", fmt(x * 100.0), fmt(y * 100.0))
    }
}

fn spread(v: &Json) -> &'static str {
    match v.as_i64() {
        Some(1) => "Reflect",
        Some(2) => "Repeat",
        _ => "Pad",
    }
}

fn stops(v: &Json) -> String {
    let mut out = String::new();
    for s in v.as_array().into_iter().flatten() {
        let _ = write!(
            out,
            r#"<GradientStop Offset="{}" Color="{}"/>"#,
            fmt(s[0].as_f64().unwrap_or(0.0)),
            color(s[1].as_u64().unwrap_or(0))
        );
    }
    out
}

fn paint(v: &Json) -> Result<SetterValue, String> {
    if v.is_null() {
        return Ok(SetterValue::Text("{x:Null}".into()));
    }
    let opacity = fmt(v["opacity"].as_f64().unwrap_or(1.0));
    Ok(match v["kind"].as_str() {
        Some("solid") => {
            let c = color(v["argb"].as_u64().unwrap_or(0));
            if opacity == "1" {
                SetterValue::Text(c)
            } else {
                SetterValue::Element(format!(
                    r#"<SolidColorBrush Color="{c}" Opacity="{opacity}"/>"#
                ))
            }
        }
        Some("linear") => SetterValue::Element(format!(
            r#"<LinearGradientBrush Opacity="{opacity}" SpreadMethod="{}" StartPoint="{}" EndPoint="{}">{}</LinearGradientBrush>"#,
            spread(&v["spread"]),
            rel_point(&v["start"]),
            rel_point(&v["end"]),
            stops(&v["stops"])
        )),
        Some("radial") => SetterValue::Element(format!(
            r#"<RadialGradientBrush Opacity="{opacity}" SpreadMethod="{}" Center="{}" GradientOrigin="{}" RadiusX="{}" RadiusY="{}">{}</RadialGradientBrush>"#,
            spread(&v["spread"]),
            rel_point(&v["center"]),
            rel_point(&v["origin"]),
            scalar(&v["radiusX"]),
            scalar(&v["radiusY"]),
            stops(&v["stops"])
        )),
        other => {
            return Err(format!(
                "Unsupported paint kind '{}'.",
                other.unwrap_or_default()
            ))
        }
    })
}

fn scalar(v: &Json) -> String {
    let s = v[0].as_f64().unwrap_or(0.5);
    if v[1].as_i64() == Some(1) {
        fmt(s)
    } else {
        format!("{}%", fmt(s * 100.0))
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::to_xaml;

    #[test]
    fn converts_rules_setters_and_button_presenter_style() {
        let json = r#"{"rules":[{"target":"Button","classes":["accent"],"pseudos":["pointerover"],"setters":[
            {"prop":"background","value":{"kind":"solid","argb":4278190335,"opacity":1}},
            {"prop":"padding","value":[1,2,3,4]},{"prop":"fontWeight","value":700}]}]}"#;
        let xaml = to_xaml(json).unwrap();
        assert!(
            xaml.contains(r#"<Style Selector="Button.accent:pointerover">"#),
            "{xaml}"
        );
        assert!(
            xaml.contains(r##"<Setter Property="Background" Value="#FF0000FF"/>"##),
            "{xaml}"
        );
        assert!(
            xaml.contains(r#"<Setter Property="Padding" Value="1,2,3,4"/>"#),
            "{xaml}"
        );
        assert!(
            xaml.contains(r#"<Setter Property="FontWeight" Value="700"/>"#),
            "{xaml}"
        );
        assert!(
            xaml.contains(
                "Button.accent:pointerover /template/ ContentPresenter#PART_ContentPresenter"
            ),
            "{xaml}"
        );
    }

    #[test]
    fn rejects_unknown_targets_and_properties() {
        assert!(to_xaml(r#"{"rules":[{"target":"Nope","setters":[]}]}"#).is_err());
        assert!(to_xaml(r#"{"rules":[{"setters":[{"prop":"nope","value":1}]}]}"#).is_err());
        assert!(to_xaml(r#"{}"#).is_err());
    }
}
