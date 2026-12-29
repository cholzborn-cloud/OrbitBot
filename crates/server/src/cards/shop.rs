//! Shopping blocks: product row, cart, order and parcel. The cart and the order are built by the
//! server only (they carry money and state); an Orbi shows products and parcels from any source.

use super::{Spec, TypeSpec, opt, req};
use crate::{product_page, product_variants};

const PRODUCT: Spec = Spec::Obj(&[
    opt("id", Spec::Text(80)),
    req("name", Spec::Text(120)),
    opt("brand", Spec::Text(80)),
    req("shop", Spec::Text(80)),
    opt("color", Spec::Color),
    req("price", Spec::Text(40)),
    opt("was", Spec::Text(40)),
    opt("image", Spec::Image),
    opt("note", Spec::Text(300)),
    opt("details", Spec::Map(product_page::MAX_DETAILS, 120)),
    opt("url", Spec::Link),
    // The large view (2026-12-20). The server fills what the product's page says
    // (`product_page.rs`) and its pictures (`card_images.rs`).
    opt("images", Spec::List(&Spec::Image, 8)),
    opt("kind", Spec::Text(60)),
    opt("rating", Spec::Num(0.0, 5.0)),
    opt("reviews", Spec::Int(0, 10_000_000)),
    opt("stock", Spec::Text(60)),
    opt("delivery", Spec::Text(60)),
    opt("about", Spec::Text(400)),
    opt("features", Spec::List(&Spec::Text(40), 8)),
    opt("pros", Spec::List(&Spec::Text(80), 6)),
    opt("cons", Spec::List(&Spec::Text(80), 6)),
    opt("offers", Spec::List(&OFFER, product_page::MAX_OFFERS)),
    opt("offerCount", Spec::Int(0, 1_000_000)),
    // What can be chosen (`product_variants.rs`); `variant` is what the Orbi asks to have preselected.
    opt("variant", Spec::Text(80)),
    opt(
        "options",
        Spec::List(&CHOICE, product_variants::MAX_OPTIONS),
    ),
    opt(
        "variants",
        Spec::List(&VARIANT, product_variants::MAX_VARIANTS),
    ),
    opt("shown", PICK),
    opt("chosen", PICK),
    opt("exact", Spec::Bool),
    opt("wish", Spec::Text(80)),
]);

const CHOICE: Spec = Spec::Obj(&[
    req("name", Spec::Text(24)),
    req(
        "values",
        Spec::Filled(&Spec::Text(32), product_variants::MAX_VALUES),
    ),
]);

/// One index into the values of each option; -1 is none.
const PICK: Spec = Spec::List(&Spec::Int(-1, 39), product_variants::MAX_OPTIONS);

const VARIANT: Spec = Spec::Obj(&[
    req("pick", PICK),
    opt("price", Spec::Text(40)),
    opt("was", Spec::Text(40)),
    opt("stock", Spec::Text(60)),
    opt("image", Spec::Image),
    opt("url", Spec::Link),
]);

/// The same product in one shop: its price, with the shipping (`total`) and when it arrives.
const OFFER: Spec = Spec::Obj(&[
    req("shop", Spec::Text(80)),
    req("price", Spec::Text(40)),
    opt("total", Spec::Text(40)),
    opt("delivery", Spec::Text(40)),
    opt("url", Spec::Link),
]);

const PRODUCTS: Spec = Spec::Obj(&[
    opt("title", Spec::Text(120)),
    req("items", Spec::Filled(&PRODUCT, super::MAX_ITEMS)),
    opt("view", Spec::View),
]);

const CART_ITEM: Spec = Spec::Obj(&[
    opt("id", Spec::Text(80)),
    req("name", Spec::Text(120)),
    req("shop", Spec::Text(80)),
    opt("color", Spec::Color),
    opt("size", Spec::Text(MAX_CART_VARIANT)),
    req("amount", Spec::Num(0.0, 1_000_000.0)),
    opt("qty", Spec::Int(1, 99)),
    opt("currency", Spec::Text(3)),
    opt("image", Spec::Image),
]);

/// Characters of a variant in the cart: a choice, and what else was wished for (`product_variants.rs`).
pub const MAX_CART_VARIANT: usize = 160;

/// Positions a cart holds: what its card lists.
pub const MAX_CART_ITEMS: usize = 30;

const CART: Spec = Spec::Obj(&[req("items", Spec::Filled(&CART_ITEM, MAX_CART_ITEMS))]);

const ORDER: Spec = Spec::Obj(&[
    req("shop", Spec::Text(80)),
    req("domain", Spec::Text(80)),
    req("color", Spec::Color),
    req("status", Spec::Text(120)),
    // The order's state name, so the app can show `status` in its own language.
    opt("state", Spec::Text(30)),
    req("items", Spec::Text(300)),
    opt("no", Spec::Text(60)),
    opt("carrier", Spec::Text(40)),
    opt("carrierColor", Spec::Color),
    opt("progress", Spec::Num(0.0, 1.0)),
    opt("problem", Spec::Bool),
    // Only on an unclear order: what "Ja, wurde bezahlt" is about.
    opt("orderId", Spec::Text(40)),
    opt("total", Spec::Text(40)),
]);

/// A parcel from any source (ADR 31 D6): the shipping mail, a shop page or the conversation. Unlike
/// `order`, it is not tied to an order placed through OrbitBot, so an Orbi may show it.
const PARCEL: Spec = Spec::Obj(&[
    req("carrier", Spec::Text(40)),
    req("number", Spec::Text(60)),
    req("status", Spec::Text(120)),
    opt("shop", Spec::Text(80)),
    opt("items", Spec::Text(300)),
    opt("eta", Spec::Text(60)),
    opt("carrierColor", Spec::Color),
    opt("progress", Spec::Num(0.0, 1.0)),
    opt("problem", Spec::Bool),
    opt("url", Spec::Link),
]);

pub const TYPES: &[TypeSpec] = &[
    TypeSpec {
        name: "products",
        server_only: false,
        spec: &PRODUCTS,
    },
    TypeSpec {
        name: "cart",
        server_only: true,
        spec: &CART,
    },
    TypeSpec {
        name: "order",
        server_only: true,
        spec: &ORDER,
    },
    TypeSpec {
        name: "parcel",
        server_only: false,
        spec: &PARCEL,
    },
];
