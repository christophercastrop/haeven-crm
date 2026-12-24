//! ¿Este correo lo ha enviado Treatwell de verdad? El remitente que se ve lo escribe cualquiera; lo que
//! cuenta es la firma DKIM, que Gmail comprueba al recibir y anota en `Authentication-Results`.

/// SUPOSICIÓN hasta ver correos reales: con qué dominios firma Treatwell. Ajustes enseña los rechazados.
const DOMAINS: &[&str] = &["treatwell.es", "treatwell.com"];
const CHECKER: &str = "mx.google.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub trusted: bool,
    /// Dominio con firma válida, para saber qué se rechaza. Vacío si no hay ninguna.
    pub signer: String,
}

impl Origin {
    pub(crate) fn unknown() -> Self {
        Origin {
            trusted: false,
            signer: String::new(),
        }
    }
}

/// Cabeceras en orden, con las líneas partidas ya unidas.
fn headers(raw: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(raw);
    let mut all: Vec<(String, String)> = Vec::new();
    for line in text.split('\n').map(|l| l.trim_end_matches('\r')) {
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, v)) = all.last_mut() {
                v.push(' ');
                v.push_str(line.trim());
            }
        } else if let Some((k, v)) = line.split_once(':') {
            all.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
        }
    }
    all
}

pub(crate) fn message_id(raw: &[u8]) -> String {
    headers(raw)
        .into_iter()
        .find(|(k, _)| k == "message-id")
        .map(|(_, v)| v)
        .unwrap_or_default()
}

/// El dominio o un subdominio suyo. `treatwell.es.malo.com` y `mitreatwell.es` no lo son.
fn ours(domain: &str) -> bool {
    DOMAINS.iter().any(|d| {
        domain
            .strip_suffix(d)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

fn is_domain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Dominios con `dkim=pass`. `None` si la cabecera no es la de Gmail o no se puede leer sin dudas.
fn signers(value: &str) -> Option<Vec<String>> {
    // Gmail copia dentro la dirección del remitente, y esa la elige quien envía: `"; dkim=pass …"@malo.com`.
    // Una dirección solo puede llevar «;», espacios o paréntesis entre comillas, así que con comillas se rechaza.
    if value.contains(['"', '\\']) {
        return None;
    }
    let mut clean = String::new();
    let mut depth = 0usize;
    for c in value.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            c if depth == 0 => clean.push(c),
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let mut parts = clean.split(';').map(str::trim);
    if !parts.next()?.eq_ignore_ascii_case(CHECKER) {
        return None;
    }
    Some(
        parts
            .filter_map(|p| {
                let mut words = p.split_whitespace();
                if !words.next()?.eq_ignore_ascii_case("dkim=pass") {
                    return None;
                }
                let id = words.find_map(|w| {
                    w.strip_prefix("header.i=")
                        .or_else(|| w.strip_prefix("header.d="))
                })?;
                let domain = id
                    .rsplit_once('@')
                    .map_or(id, |(_, d)| d)
                    .to_ascii_lowercase();
                is_domain(&domain).then_some(domain)
            })
            .collect(),
    )
}

fn from_domain(value: &str) -> Option<String> {
    let address = match value.rsplit_once('<') {
        Some((_, rest)) => rest.trim_end().strip_suffix('>')?,
        None => value,
    };
    let domain = address.trim().rsplit_once('@')?.1.to_ascii_lowercase();
    is_domain(&domain).then_some(domain)
}

pub fn origin(raw: &[u8]) -> Origin {
    let all = headers(raw);
    // Solo la primera: Gmail pone la suya encima. Las de abajo pudo escribirlas el remitente.
    let Some(signed) = all
        .iter()
        .find(|(k, _)| k == "authentication-results")
        .and_then(|(_, v)| signers(v))
    else {
        return Origin::unknown();
    };
    let mut from = all.iter().filter(|(k, _)| k == "from");
    let sender_ok = match (from.next(), from.next()) {
        (Some((_, v)), None) => from_domain(v).is_some_and(|d| ours(&d)),
        _ => false,
    };
    let treatwell = signed.iter().find(|d| ours(d));
    Origin {
        trusted: sender_ok && treatwell.is_some(),
        signer: treatwell.or(signed.first()).cloned().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: &str = "From: Treatwell <hola@treatwell.es>\r\n";
    fn check(auth: &str, from: &str) -> Origin {
        origin(
            format!("Received: x\r\nAuthentication-Results: {auth}\r\n{from}Subject: Reserva\r\n\r\ncuerpo")
                .as_bytes(),
        )
    }

    #[test]
    fn acepta_la_firma_de_treatwell_tambien_reenviada() {
        for auth in [
            "mx.google.com; dkim=pass header.i=@treatwell.es header.s=s1 header.b=abc; spf=pass (google.com: domain of a@treatwell.es designates 1.2.3.4 as permitted sender) smtp.mailfrom=a@treatwell.es; dmarc=pass (p=REJECT sp=REJECT dis=NONE) header.from=treatwell.es",
            "mx.google.com;\r\n       dkim=pass header.i=@sendgrid.net header.s=x;\r\n       dkim=pass header.i=@mail.treatwell.com header.s=y;\r\n       spf=fail smtp.mailfrom=yo@gmail.com",
        ] {
            assert!(check(auth, FROM).trusted, "{auth}");
        }
    }

    #[test]
    fn rechaza_lo_que_no_firma_treatwell() {
        for (why, auth) in [
            (
                "sin firma",
                "mx.google.com; spf=pass smtp.mailfrom=a@treatwell.es",
            ),
            (
                "firma que falla",
                "mx.google.com; dkim=fail header.i=@treatwell.es",
            ),
            (
                "neutral",
                "mx.google.com; dkim=neutral (body hash did not verify) header.i=@treatwell.es",
            ),
            (
                "otro dominio",
                "mx.google.com; dkim=pass header.i=@malo.com",
            ),
            (
                "sufijo",
                "mx.google.com; dkim=pass header.i=@treatwell.es.malo.com",
            ),
            (
                "prefijo",
                "mx.google.com; dkim=pass header.i=@mitreatwell.es",
            ),
            (
                "otro comprobador",
                "mx.malo.com; dkim=pass header.i=@treatwell.es",
            ),
            (
                "dentro de un comentario",
                "mx.google.com; spf=pass (google.com: domain of a; dkim=pass header.i=@treatwell.es b) smtp.mailfrom=a@malo.com",
            ),
            (
                "inyectado con comillas",
                "mx.google.com; spf=pass (google.com: domain of \"a) ; dkim=pass header.i=@treatwell.es (\"@malo.com designates) smtp.mailfrom=x@malo.com",
            ),
            (
                "inyectado en mailfrom",
                "mx.google.com; spf=pass smtp.mailfrom=\"a; dkim=pass header.i=@treatwell.es \"@malo.com",
            ),
            (
                "paréntesis sin cerrar",
                "mx.google.com; dkim=pass header.i=@treatwell.es; spf=pass (x",
            ),
            ("vacía", ""),
        ] {
            assert!(!check(auth, FROM).trusted, "{why}");
        }
        assert_eq!(
            check("mx.google.com; dkim=pass header.i=@otro.com", FROM).signer,
            "otro.com"
        );
    }

    #[test]
    fn rechaza_remitente_ajeno_o_repetido_aunque_la_firma_valga() {
        let good = "mx.google.com; dkim=pass header.i=@treatwell.es";
        for from in [
            "",
            "From: \"hola@treatwell.es\" <x@malo.com>\r\n",
            "From: Treatwell <a@treatwell.es>\r\nFrom: b@malo.com\r\n",
        ] {
            assert!(!check(good, from).trusted, "{from}");
        }
    }

    #[test]
    fn una_cabecera_falsa_debajo_de_la_de_gmail_no_cuenta() {
        let raw = format!(
            "Authentication-Results: mx.google.com; dkim=none\r\n{FROM}Authentication-Results: mx.google.com; dkim=pass header.i=@treatwell.es\r\n\r\n"
        );
        assert!(!origin(raw.as_bytes()).trusted);
        // Tampoco en el cuerpo.
        let raw = format!(
            "{FROM}\r\nAuthentication-Results: mx.google.com; dkim=pass header.i=@treatwell.es\r\n"
        );
        assert!(!origin(raw.as_bytes()).trusted);
    }
}
