use serde::{Deserialize, Serialize};

/// Una preferencia que se puede apuntar en la ficha.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitDef {
    pub key: &'static str,
    pub label: &'static str,
    /// Admite varios valores (aficiones) o uno solo (bebida).
    pub multi: bool,
    pub options: &'static [&'static str],
    pub free_text: bool,
}

/// RGPD: aquí NO se añaden datos de salud (alergias, piel, medicación). Solo existe el aviso
/// genérico `precaucion`, sin detalle.
pub const TRAITS: &[TraitDef] = &[
    TraitDef {
        key: "bebida",
        label: "Qué le ofreces de beber",
        multi: false,
        options: &["Café solo", "Café con leche", "Cortado", "Té", "Agua", "Agua con gas", "Cerveza", "Refresco", "Nada"],
        free_text: true,
    },
    TraitDef {
        key: "conversacion",
        label: "Conversación",
        multi: false,
        options: &["Le gusta hablar", "Prefiere silencio", "Según el día"],
        free_text: false,
    },
    TraitDef { key: "profesion", label: "A qué se dedica", multi: false, options: &[], free_text: true },
    TraitDef {
        key: "aficiones",
        label: "Aficiones",
        multi: true,
        options: &[
            "Fútbol", "Gimnasio", "Running", "Ciclismo", "Pádel", "Pesca", "Motor", "Videojuegos", "Cine y series", "Viajes",
            "Cocina", "Lectura",
        ],
        free_text: true,
    },
    TraitDef { key: "equipo", label: "Equipo", multi: false, options: &["Barça", "Real Madrid", "Atlético", "Valencia"], free_text: true },
    TraitDef {
        key: "musica",
        label: "Música",
        multi: true,
        options: &["Reggaeton", "Rap / Hip-hop", "Pop", "Rock", "Electrónica", "Flamenco"],
        free_text: true,
    },
    TraitDef { key: "familia", label: "Familia", multi: true, options: &["Tiene pareja", "Tiene hijos", "Tiene mascota"], free_text: false },
    TraitDef {
        key: "ambiente",
        label: "Detalles del servicio",
        multi: true,
        options: &["Toalla caliente", "Agua templada", "Agua fría", "Masaje al lavar", "Sin colonia al final"],
        free_text: true,
    },
    TraitDef {
        key: "estilo",
        label: "Estilo habitual",
        multi: true,
        options: &["Degradado bajo", "Degradado medio", "Degradado alto", "Tijera", "Clásico", "Barba perfilada", "Barba larga"],
        free_text: true,
    },
    TraitDef {
        key: "perfume",
        label: "Perfumes que le gustan",
        multi: true,
        options: &[
            "Árabe", "Amaderado", "Dulce", "Cítrico", "Fresco", "Especiado", "Oud", "Ámbar", "Floral", "Acuático", "Gourmand",
            "Almizclado",
        ],
        free_text: false,
    },
    TraitDef { key: "precaucion", label: "Aviso", multi: false, options: &["Consultar antes del servicio"], free_text: false },
];

pub const TRAIT_MAX_CHARS: usize = 60;

/// Cambia cuando cambia el texto que se le lee al cliente.
pub const CONSENT_TEXT_VERSION: &str = "2026-12-v1";

pub const PAYMENT_METHODS: &[(&str, &str)] = &[
    ("treatwell", "Treatwell"),
    ("card", "Tarjeta"),
    ("cash", "Efectivo"),
    ("bizum", "Bizum"),
    ("subscription", "Suscripción"),
    ("voucher", "Bono"),
    ("other", "Otro"),
];

/// Servicio tal como llega de un archivo de catálogo.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceInput {
    pub category: String,
    pub name: String,
    #[serde(default)]
    pub duration_min: Option<i64>,
    pub price_eur: f64,
    #[serde(default = "one")]
    pub sessions: i64,
}

fn one() -> i64 {
    1
}

/// Catálogo genérico para probar la app. El de cada barbería se importa y no va en el repositorio.
pub fn example_catalog() -> Vec<ServiceInput> {
    serde_json::from_str(include_str!("../../../catalogo.ejemplo.json")).expect("catálogo de ejemplo válido")
}
