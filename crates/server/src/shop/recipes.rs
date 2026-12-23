//! Pay recipes (ADR 30): how the server-owned pay container fills the checkout of one shop.
//! A routine can only pay at a shop that has a recipe here. Tonight the only recipe is the test
//! fake shop (`SHOP_TEST_ORIGIN`, loopback only), so no real shop can be paid without a card
//! until the maintainer has a recipe for it reviewed and added.

/// The CSS selectors of the card form of a checkout.
#[derive(Debug, Clone, PartialEq)]
pub struct Fields {
    pub number: &'static str,
    pub expiry: &'static str,
    pub cvc: &'static str,
    pub holder: &'static str,
}

/// The page after the click, in words the shop writes.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    pub origin: String,
    /// The checkout address must start with this path.
    pub checkout_path: &'static str,
    /// Reads the total the shop wants to charge (`get text`).
    pub total_selector: &'static str,
    pub fields: Fields,
    /// A routine must ask the user whenever this checkout requires a security code.
    pub cvc_required: bool,
    pub submit: &'static str,
    /// The confirmation text; the order number is the word right after it.
    pub confirm_marker: &'static str,
    pub decline_markers: &'static [&'static str],
    /// 3-D Secure or a CAPTCHA: the server cannot go on, a person has to.
    pub wait_markers: &'static [&'static str],
    /// The test shop is started inside the pay container first (loopback test origin only).
    pub seed_fake_shop: bool,
}

impl Recipe {
    /// Whether the order's checkout address is one this recipe knows how to fill.
    pub fn accepts(&self, checkout_url: &str) -> bool {
        let Ok(url) = reqwest::Url::parse(checkout_url) else {
            return false;
        };
        super::origin_of(checkout_url).as_deref() == Some(self.origin.as_str())
            && url.path().starts_with(self.checkout_path)
    }
}

/// The recipe for a shop origin, or `None`: then nothing pays without a card.
pub fn for_origin(origin: &str) -> Option<Recipe> {
    let test = super::test_origin()?;
    (test == origin).then_some(Recipe {
        origin: test,
        checkout_path: "/checkout",
        total_selector: "#total",
        fields: Fields {
            number: "#cc-number",
            expiry: "#cc-exp",
            cvc: "#cc-cvc",
            holder: "#cc-name",
        },
        submit: "form button[type=submit]",
        confirm_marker: "Bestellung Nr.",
        decline_markers: &["Zahlung abgelehnt"],
        wait_markers: &["3-D Secure"],
        // The loopback fixture accepts a blank code. Keep the four fill steps in the batch.
        cvc_required: false,
        seed_fake_shop: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_test_origin_has_a_recipe_and_only_for_its_checkout() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        super::super::set_test_origin(None);
        assert!(for_origin("http://127.0.0.1:4242").is_none());
        assert!(for_origin("https://www.otto.de").is_none());
        super::super::set_test_origin(Some("http://127.0.0.1:4242".into()));
        let recipe = for_origin("http://127.0.0.1:4242").unwrap();
        assert!(for_origin("https://www.otto.de").is_none());
        assert!(for_origin("http://127.0.0.1:4243").is_none());
        assert!(recipe.accepts("http://127.0.0.1:4242/checkout?p=p1"));
        assert!(!recipe.accepts("http://127.0.0.1:4242/p/p1"));
        assert!(!recipe.accepts("http://127.0.0.1:4243/checkout"));
        super::super::set_test_origin(None);
    }
}
