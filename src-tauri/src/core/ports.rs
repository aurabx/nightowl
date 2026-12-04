//! Chooses the TCP port a local service binds to.
//!
//! A debug build may move a busy configured port to the next free one, so
//! `tauri dev` can run beside an installed NightOwl. A release build never
//! moves: a busy configured port is an error. `config.json` keeps the
//! configured port either way, and the port actually bound is reported at
//! runtime.

use std::io;

/// Ports above the configured one that a fallback bind may try.
pub const FALLBACK_SPAN: u16 = 50;

/// Returns the ports to try, in order, for a service configured on `start`.
///
/// Without fallback the list is only `start`, and `reserved` is ignored. A
/// strict bind either uses the configured port or fails. With fallback the
/// list is `start` and up to `FALLBACK_SPAN` ports above it, capped at 65535.
/// Ports in `reserved` are skipped, so two services never share a port.
pub fn candidate_ports(start: u16, allow_fallback: bool, reserved: &[u16]) -> Vec<u16> {
    if !allow_fallback {
        return vec![start];
    }
    let last = start.saturating_add(FALLBACK_SPAN);
    (start..=last)
        .filter(|port| !reserved.contains(port))
        .collect()
}

/// Returns true when a bind failed only because the address is already in use.
pub fn is_addr_in_use(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::AddrInUse
}

/// Calls `bind` on each candidate in order and returns the first success,
/// with the port it bound.
///
/// Stops at the first error that is not `AddrInUse`. When every candidate is
/// busy, returns the error from the first candidate.
pub fn bind_first_free<T>(
    candidates: &[u16],
    mut bind: impl FnMut(u16) -> io::Result<T>,
) -> io::Result<(T, u16)> {
    let mut first_busy: Option<io::Error> = None;
    for &port in candidates {
        match bind(port) {
            Ok(bound) => return Ok((bound, port)),
            Err(error) if is_addr_in_use(&error) => {
                first_busy.get_or_insert(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(first_busy.unwrap_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "no candidate ports to bind")
    }))
}

/// Describes the range a failed bind tried, for an error message. Empty when
/// only the configured port was tried.
pub fn tried_note(candidates: &[u16]) -> String {
    match (candidates.first(), candidates.last()) {
        (Some(first), Some(last)) if first != last => format!(" (tried {first}-{last})"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn strict_yields_only_the_configured_port() {
        assert_eq!(candidate_ports(11112, false, &[11112]), vec![11112]);
    }

    #[test]
    fn fallback_yields_the_configured_port_then_the_span_in_order() {
        let ports = candidate_ports(11112, true, &[]);
        assert_eq!(ports.first(), Some(&11112));
        assert_eq!(ports.last(), Some(&11162));
        assert_eq!(ports.len(), FALLBACK_SPAN as usize + 1);
        assert!(ports.windows(2).all(|pair| pair[0] + 1 == pair[1]));
    }

    #[test]
    fn fallback_skips_reserved_ports() {
        let ports = candidate_ports(7300, true, &[7300, 7302]);
        assert!(!ports.contains(&7300));
        assert!(!ports.contains(&7302));
        assert_eq!(ports[0], 7301);
        assert_eq!(ports[1], 7303);
    }

    #[test]
    fn fallback_stops_at_the_highest_port() {
        assert_eq!(
            candidate_ports(65530, true, &[]),
            vec![65530, 65531, 65532, 65533, 65534, 65535]
        );
    }

    #[test]
    fn bind_first_free_moves_past_a_busy_port() {
        let holder = TcpListener::bind("0.0.0.0:0").expect("hold an ephemeral port");
        let busy = holder.local_addr().expect("holder address").port();
        let candidates = candidate_ports(busy, true, &[]);

        let (listener, bound) =
            bind_first_free(&candidates, |port| TcpListener::bind(("0.0.0.0", port)))
                .expect("a free port in the span");

        assert_ne!(bound, busy);
        assert_eq!(listener.local_addr().expect("bound address").port(), bound);
    }

    #[test]
    fn bind_first_free_strict_fails_on_a_busy_port() {
        let holder = TcpListener::bind("0.0.0.0:0").expect("hold an ephemeral port");
        let busy = holder.local_addr().expect("holder address").port();
        let candidates = candidate_ports(busy, false, &[]);

        let error = bind_first_free(&candidates, |port| TcpListener::bind(("0.0.0.0", port)))
            .expect_err("strict bind must not move");

        assert!(is_addr_in_use(&error));
    }

    #[test]
    fn tried_note_is_empty_for_a_single_candidate() {
        assert_eq!(tried_note(&[11112]), "");
        assert_eq!(tried_note(&[11112, 11113, 11114]), " (tried 11112-11114)");
    }
}
