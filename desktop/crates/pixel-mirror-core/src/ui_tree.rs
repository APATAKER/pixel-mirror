use anyhow::Context;

use crate::types::{UiBounds, UiNode};

pub fn parse_ui_tree(xml: &str, include_invisible: bool) -> anyhow::Result<Vec<UiNode>> {
    let trimmed = xml.trim();
    let xml_start = trimmed
        .find("<?xml")
        .or_else(|| trimmed.find("<hierarchy"))
        .context("uiautomator output did not contain XML hierarchy")?;
    let doc = roxmltree::Document::parse(&trimmed[xml_start..])
        .context("failed to parse uiautomator XML")?;

    let mut roots = Vec::new();
    for child in doc.root_element().children().filter(|n| n.is_element()) {
        if child.has_tag_name("node") {
            if let Some(node) = parse_node(child, include_invisible) {
                roots.push(node);
            }
        }
    }
    Ok(roots)
}

fn parse_node(el: roxmltree::Node<'_, '_>, include_invisible: bool) -> Option<UiNode> {
    let bounds = parse_bounds(el.attribute("bounds").unwrap_or("[0,0][0,0]"));
    let visible = bounds.right > bounds.left && bounds.bottom > bounds.top;

    let mut children = Vec::new();
    for child in el.children().filter(|n| n.is_element()) {
        if child.has_tag_name("node") {
            if let Some(parsed) = parse_node(child, include_invisible) {
                children.push(parsed);
            }
        }
    }

    if !include_invisible && !visible && children.is_empty() {
        return None;
    }

    Some(UiNode {
        text: el.attribute("text").unwrap_or("").to_string(),
        content_desc: el.attribute("content-desc").unwrap_or("").to_string(),
        resource_id: el.attribute("resource-id").unwrap_or("").to_string(),
        class: el.attribute("class").unwrap_or("").to_string(),
        package: el.attribute("package").unwrap_or("").to_string(),
        bounds,
        clickable: parse_bool(el.attribute("clickable")),
        scrollable: parse_bool(el.attribute("scrollable")),
        focused: parse_bool(el.attribute("focused")),
        enabled: parse_bool(el.attribute("enabled")),
        checked: parse_bool(el.attribute("checked")),
        selected: parse_bool(el.attribute("selected")),
        visible,
        children,
    })
}

fn parse_bool(val: Option<&str>) -> bool {
    matches!(val, Some("true"))
}

pub fn parse_bounds(raw: &str) -> UiBounds {
    let nums: Vec<i32> = raw
        .split(|c: char| !c.is_ascii_digit() && c != '-')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<i32>().ok())
        .collect();

    if nums.len() == 4 {
        let (left, top, right, bottom) = (nums[0], nums[1], nums[2], nums[3]);
        UiBounds {
            left,
            top,
            right,
            bottom,
            center_x: (left + right) / 2,
            center_y: (top + bottom) / 2,
        }
    } else {
        UiBounds {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
            center_x: 0,
            center_y: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uiautomator_xml_and_filters_invisible() {
        let xml = r#"
UI hierchary dumped to: /data/local/tmp/ui.xml
<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="0">
  <node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="com.google.android.apps.nexuslauncher" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][1080,2424]">
    <node index="0" text="Settings" resource-id="com.android.launcher3:id/icon" class="android.widget.TextView" package="com.google.android.apps.nexuslauncher" content-desc="Settings" clickable="true" enabled="true" focused="false" scrollable="false" checked="false" selected="false" bounds="[100,200][300,400]" />
    <node index="1" text="Hidden" resource-id="hidden" class="android.view.View" package="com.google.android.apps.nexuslauncher" content-desc="" clickable="false" enabled="false" focused="false" scrollable="false" checked="false" selected="false" bounds="[0,0][0,0]" />
  </node>
</hierarchy>
"#;

        let visible_only = parse_ui_tree(xml, false).unwrap();
        assert_eq!(visible_only.len(), 1);
        assert_eq!(visible_only[0].children.len(), 1);
        let btn = &visible_only[0].children[0];
        assert_eq!(btn.text, "Settings");
        assert_eq!(btn.bounds.center_x, 200);
        assert_eq!(btn.bounds.center_y, 300);
        assert!(btn.clickable);

        let all = parse_ui_tree(xml, true).unwrap();
        assert_eq!(all[0].children.len(), 2);
        assert!(!all[0].children[1].visible);
    }
}
