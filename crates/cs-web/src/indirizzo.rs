//! The address of whoever makes a request, behind one or more proxies (3 December 2026).
//!
//! It serves the limits on the public forms and on access, and it is written in the sign-up
//! consents. Previously `X-Forwarded-For` was only trusted from a loopback connection, and
//! its **first** address was taken. Two problems:
//!
//! - in a container the proxy (Traefik) does not arrive from loopback but from the Docker
//!   network: the server saw everyone with the proxy's address, and per-address limits became
//!   limits for everyone;
//! - the first address of the header is written by whoever makes the request: sending a
//!   different one each time was enough to evade the limits.
//!
//! Now: among the trusted proxies (loopback, plus the `proxy_fidati` networks) the header is
//! read **from the right**, every trusted proxy appends who talked to it, and the walk stops
//! at the first address that is not a trusted proxy. The leftmost address may have been
//! written by anyone and does not count.

use std::net::IpAddr;

use axum::http::HeaderMap;
pub use ipnet::IpNet;

/// Parses the trusted proxy networks, from the configuration file or the environment
/// variable: `10.0.0.0/8`, `fd00::/8`, or a single address (`172.18.0.5`, which becomes a
/// host network). Empty entries are skipped; anything that is neither a network nor an
/// address is an error.
pub fn proxy_fidati<S: AsRef<str>>(voci: &[S]) -> Result<Vec<IpNet>, String> {
    voci.iter()
        .map(|v| v.as_ref().trim())
        .filter(|v| !v.is_empty())
        .map(|v| {
            v.parse::<IpNet>()
                .or_else(|_| v.parse::<IpAddr>().map(IpNet::from))
                .map_err(|_| format!("proxy fidato «{v}»: serve una rete (10.0.0.0/8) o un indirizzo"))
        })
        .collect()
}

/// Who made the request, as a string.
///
/// `peer` is the connection address. When it is a trusted proxy (loopback or in `fidati`),
/// the `X-Forwarded-For` chain is walked right-to-left through trusted proxies, stopping at
/// the first non-trusted (or unparseable) entry — the real client. From an untrusted peer
/// the header is ignored entirely. With no `peer` (in-process tests over no network) the
/// last header entry is the fallback, else "sconosciuto" (unknown).
pub(crate) fn client_ip(peer: Option<IpAddr>, headers: &HeaderMap, fidati: &[IpNet]) -> String {
    // Tutte le intestazioni `X-Forwarded-For`, nell'ordine: valgono come una sola lista.
    let catena: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .collect();
    let Some(peer) = peer else {
        return catena.last().filter(|v| !v.is_empty()).map(|v| (*v).to_owned()).unwrap_or_else(|| "sconosciuto".into());
    };
    let fidato = |ip: &IpAddr| ip.is_loopback() || fidati.iter().any(|n| n.contains(ip));
    let mut ip = peer.to_canonical();
    if fidato(&ip) {
        for voce in catena.iter().rev() {
            // Una voce che non è un indirizzo (scritta male, o con la porta): ci si ferma
            // all'ultimo proxy fidato, che è comunque un indirizzo vero.
            let Ok(prima) = voce.parse::<IpAddr>() else { break };
            ip = prima.to_canonical();
            if !fidato(&ip) {
                break;
            }
        }
    }
    ip.to_string()
}

/// The key for per-address limits (public forms, access, automatic checks): an IPv4 address
/// as-is, the /64 network for an IPv6 (so a whole home prefix shares one budget), and
/// anything that is not an address unchanged. IPv4-mapped IPv6 addresses count as IPv4.
pub(crate) fn chiave_limite(ip: &str) -> String {
    match ip.parse::<IpAddr>().map(|a| a.to_canonical()) {
        Ok(IpAddr::V6(v6)) => {
            let rete = u128::from(v6) & !((1u128 << 64) - 1);
            format!("{}/64", std::net::Ipv6Addr::from(rete))
        }
        Ok(v4) => v4.to_string(),
        Err(_) => ip.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Limiting keys group every address of an IPv6 /64; the form brake counts a whole
    /// network once.
    #[test]
    fn limiti_per_rete_ipv6() {
        assert_eq!(chiave_limite("2001:db8:1:2:aaaa::1"), "2001:db8:1:2::/64");
        assert_eq!(chiave_limite("2001:db8:1:2:ffff:ffff:ffff:ffff"), chiave_limite("2001:db8:1:2::7"));
        assert_ne!(chiave_limite("2001:db8:1:2::1"), chiave_limite("2001:db8:1:3::1"));
        assert_eq!(chiave_limite("198.51.100.7"), "198.51.100.7");
        assert_eq!(chiave_limite("::ffff:198.51.100.7"), "198.51.100.7");
        assert_eq!(chiave_limite("sconosciuto"), "sconosciuto");
        // Il freno dei moduli: cambiare indirizzo dentro la stessa /64 non dà richieste in più.
        let freno = crate::iscrizione::IpLimiter::default();
        let ammessi = (1..=10).filter(|i| freno.allow("iscrizione", &format!("2001:db8:1:2::{i:x}"))).count();
        assert_eq!(ammessi, 3);
        assert!(freno.allow("iscrizione", "2001:db8:1:3::1"), "un'altra rete ha i suoi");
    }

    /// A `HeaderMap` holding the given `X-Forwarded-For` header values.
    fn h(voci: &[&str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for v in voci {
            h.append("x-forwarded-for", v.parse().unwrap());
        }
        h
    }

    /// Parses a string into an `IpAddr` (test helper).
    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    /// Behind a trusted proxy the real client counts, entries written by the browser
    /// on the left do not, and non-address entries stop the walk.
    #[test]
    fn dietro_un_proxy_fidato_vale_chi_gli_ha_parlato() {
        let fidati = proxy_fidati(&["10.0.0.0/8"]).unwrap();
        // Traefik sulla rete di Docker aggiunge in fondo l'indirizzo vero.
        assert_eq!(client_ip(ip("10.0.1.176"), &h(&["198.51.100.7"]), &fidati), "198.51.100.7");
        // Quello che il browser ha scritto da sé, a sinistra, non conta.
        assert_eq!(client_ip(ip("10.0.1.176"), &h(&["203.0.113.9, 198.51.100.7"]), &fidati), "198.51.100.7");
        assert_eq!(client_ip(ip("10.0.1.176"), &h(&["203.0.113.9", "198.51.100.7"]), &fidati), "198.51.100.7");
        // Due proxy fidati di fila: si salta anche il secondo.
        assert_eq!(client_ip(ip("10.0.1.176"), &h(&["1.2.3.4, 198.51.100.7, 10.0.2.3"]), &fidati), "198.51.100.7");
        // Una voce che non è un indirizzo: ci si ferma all'ultimo proxy.
        assert_eq!(client_ip(ip("10.0.1.176"), &h(&["198.51.100.7, sconosciuto"]), &fidati), "10.0.1.176");
        // Senza intestazione: il proxy stesso.
        assert_eq!(client_ip(ip("10.0.1.176"), &HeaderMap::new(), &fidati), "10.0.1.176");
    }

    /// From an untrusted peer the header is ignored entirely.
    #[test]
    fn da_chi_non_e_fidato_l_intestazione_non_conta() {
        // Nessun proxy configurato: la rete di Docker non è fidata.
        assert_eq!(client_ip(ip("10.0.1.176"), &h(&["198.51.100.7"]), &[]), "10.0.1.176");
        // Collegato direttamente da internet, con un'intestazione inventata.
        let fidati = proxy_fidati(&["10.0.0.0/8"]).unwrap();
        assert_eq!(client_ip(ip("198.51.100.7"), &h(&["127.0.0.1"]), &fidati), "198.51.100.7");
    }

    /// Loopback stays trusted, but the rightmost header entry still wins, and an IPv4
    /// seen through an IPv6 socket is handled.
    #[test]
    fn loopback_resta_fidato_ma_vale_la_voce_di_destra() {
        // Un proxy sulla stessa macchina (nginx con `proxy_add_x_forwarded_for`): prima
        // valeva il primo indirizzo, che il browser può inventare.
        assert_eq!(client_ip(ip("127.0.0.1"), &h(&["203.0.113.9, 198.51.100.7"]), &[]), "198.51.100.7");
        assert_eq!(client_ip(ip("::1"), &h(&["2001:db8::7"]), &[]), "2001:db8::7");
        // Indirizzo IPv4 visto da un socket IPv6.
        let fidati = proxy_fidati(&["10.0.0.0/8"]).unwrap();
        assert_eq!(client_ip(ip("::ffff:10.0.1.176"), &h(&["198.51.100.7"]), &fidati), "198.51.100.7");
    }

    /// Networks and single addresses in the configuration are accepted and parse errors
    /// are reported.
    #[test]
    fn reti_e_indirizzi_nella_configurazione() {
        let r = proxy_fidati(&["10.0.0.0/8", " 172.18.0.5 ", "", "fd00::/8"]).unwrap();
        assert_eq!(r.len(), 3);
        assert!(r[1].contains(&"172.18.0.5".parse::<IpAddr>().unwrap()));
        assert!(proxy_fidati(&["10.0.0.0/33"]).is_err());
        assert!(proxy_fidati(&["traefik"]).is_err());
    }
}
