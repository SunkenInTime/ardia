pub use webkit::link_menu::*;

#[cfg(test)]
mod tests {
    #[test]
    fn chromium_copy_link_address_asks_the_app_and_gets_the_clean_link() {
        let policy = crate::policy::AppPolicy::new(std::sync::Weak::new(), []);
        let ask = |link: &str| {
            engine::policy::answer_json(
                &policy,
                &serde_json::json!({"question": "linkToCopy", "tab": 3, "value": link}),
            )
        };
        assert_eq!(
            ask("https://shop.example/item?utm_source=news&id=7&fbclid=abc&gclid=x"),
            Some(serde_json::json!("https://shop.example/item?id=7"))
        );
        assert_eq!(
            ask("https://shop.example/item?id=7"),
            Some(serde_json::json!("https://shop.example/item?id=7"))
        );
        assert_eq!(ask(""), None);
    }
}
