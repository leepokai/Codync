//! A connection's far end on Linux: the kernel's tables of TCP sockets name the user of each.

use super::{Holder, Link, told};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind};
use std::net::{IpAddr, SocketAddr};

const ROOT: u32 = 0;

pub(super) fn holder(link: Link, accounts: &[u32]) -> Holder {
    // A table that isn't there (no IPv6) or can't be read holds no line, like the one of a kernel that fills none in.
    let lines = ["/proc/net/tcp", "/proc/net/tcp6"]
        .into_iter()
        .map(File::open)
        .filter(|table| !table.as_ref().is_err_and(|e| e.kind() == ErrorKind::NotFound))
        .filter_map(|table| told("for its table of connections", table))
        // The first line names the columns.
        .flat_map(|table| {
            BufReader::new(table).lines().skip(1).map_while(|line| told("for its table of connections", line))
        });
    in_table(lines, link, accounts)
}

fn in_table(lines: impl Iterator<Item = String>, link: Link, accounts: &[u32]) -> Holder {
    let (near, far) = (written(link.near), written(link.far));
    let mut lines = lines.peekable();
    if lines.peek().is_none() {
        return Holder::Untold;
    }
    for line in lines {
        let mut fields = line.split_ascii_whitespace().skip(1);
        let (Some(local), Some(remote)) = (fields.next(), fields.next()) else { continue };
        let is = |address: &[String], text: &str| address.iter().any(|form| form == text);
        if is(&far, local) && is(&near, remote) {
            // Between the two: state, queues, timer, retransmits; then the time-out.
            let user = fields.nth(4).and_then(|user| user.parse().ok());
            let inode = fields.nth(1).and_then(|inode| inode.parse().ok());
            return of_socket(user, inode, accounts);
        }
    }
    Holder::Nobody
}

/// Who holds the socket the table gives this `user` and `inode`. One no program has open (not taken yet, or closed) has
/// inode 0, and its user is root whoever it was meant for, or the listener's on newer kernels.
fn of_socket(user: Option<u32>, inode: Option<u64>, accounts: &[u32]) -> Holder {
    match (user, inode) {
        (Some(ROOT), Some(0)) => Holder::Nobody,
        (Some(user), Some(_)) if accounts.contains(&user) => Holder::Ours,
        (Some(ROOT), Some(_)) => Holder::System,
        (Some(_), Some(1..)) => Holder::Theirs,
        _ => Holder::Nobody,
    }
}

/// `address` as the tables write it: the kernel's 32-bit words in hexadecimal, and the port. An IPv4 connection to an
/// IPv6 socket stands in the second table, as IPv6 writes it.
fn written(address: SocketAddr) -> Vec<String> {
    // Writing into a String can't fail.
    let form = |ip: &[u8]| {
        let mut text = String::new();
        for &word in ip.as_chunks().0 {
            let _ = write!(text, "{:08X}", u32::from_ne_bytes(word));
        }
        let _ = write!(text, ":{:04X}", address.port());
        text
    };
    match address.ip() {
        IpAddr::V4(ip) => vec![form(&ip.octets()), form(&ip.to_ipv6_mapped().octets())],
        IpAddr::V6(ip) => vec![form(&ip.octets())],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 1000;

    /// The far end's holder in a table with this connection's near end and `far`, its far end's line.
    fn with(far: &str) -> Holder {
        let link = Link::new("127.0.0.1:50000".parse().expect("valid"), "127.0.0.1:19222".parse().expect("valid"));
        let near = "  0: 0100007F:C350 0100007F:4B16 01 00000000:00000000 00:00000000 00000000  1000        0 7001 1";
        in_table([near, far].into_iter().map(str::to_owned), link, &[ME])
    }

    /// The far end's line, held by `user` with `inode`, as a little-endian kernel writes it.
    fn line(user: u32, inode: u64) -> String {
        format!("  1: 0100007F:4B16 0100007F:C350 01 00000000:00000000 00:00000000 00000000  {user}        0 {inode} 1")
    }

    #[test]
    fn the_table_tells_whose_program_took_a_connection() {
        assert_eq!(with(&line(ME, 7002)), Holder::Ours);
        assert_eq!(with(&line(ROOT, 7002)), Holder::System);
        assert_eq!(with(&line(ME + 1, 7002)), Holder::Theirs);
        let mapped = "  1: 0000000000000000FFFF00000100007F:4B16 0000000000000000FFFF00000100007F:C350 01 \
                      00000000:00000000 00:00000000 00000000  1001        0 7002 1";
        assert_eq!(with(mapped), Holder::Theirs, "taken by an IPv6 socket");
    }

    #[test]
    fn a_connection_no_program_took_yet_is_nobodys() {
        assert_eq!(with(&line(ROOT, 0)), Holder::Nobody, "root's only by name");
        assert_eq!(with(&line(ME + 1, 0)), Holder::Nobody);
        assert_eq!(with(&line(ME, 0)), Holder::Ours, "waiting in this user's own listener");
        assert_eq!(with(""), Holder::Nobody);
    }

    #[test]
    fn only_tables_without_a_line_tell_nothing() {
        let link = Link::new("127.0.0.1:50000".parse().expect("valid"), "127.0.0.1:19222".parse().expect("valid"));
        assert_eq!(in_table(std::iter::empty(), link, &[ME]), Holder::Untold);
        let another =
            "  0: 0100007F:0277 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 7000 1";
        assert_eq!(in_table([another.to_owned()].into_iter(), link, &[ME]), Holder::Nobody, "both ends are gone");
    }
}
