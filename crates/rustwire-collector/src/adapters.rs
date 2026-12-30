use rustwire_core::{Bytes, Interface};
use std::{collections::HashMap, io, ptr::null_mut};
use windows_sys::Win32::NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp};

#[derive(Default)]
pub struct AdapterMonitor(HashMap<u64, Bytes>);

pub(crate) fn name(wide: &[u16]) -> String {
    String::from_utf16_lossy(&wide[..wide.iter().position(|c| *c == 0).unwrap_or(wide.len())])
}
fn delta(prev: Option<Bytes>, now: Bytes) -> Option<Bytes> {
    let p = prev?;
    Some(Bytes {
        rx: now.rx.checked_sub(p.rx)?,
        tx: now.tx.checked_sub(p.tx)?,
    })
}
struct Table(*mut MIB_IF_TABLE2);
impl Drop for Table {
    fn drop(&mut self) {
        // SAFETY: Owned by this Table after exactly one successful GetIfTable2 call.
        unsafe { FreeMibTable(self.0.cast()) }
    }
}
impl AdapterMonitor {
    pub fn sample(&mut self) -> io::Result<Vec<Interface>> {
        let mut ptr = null_mut();
        // SAFETY: GetIfTable2 returns a variable-length system allocated array.
        let status = unsafe { GetIfTable2(&mut ptr) };
        if status != 0 || ptr.is_null() {
            self.0.clear();
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let table = Table(ptr);
        // SAFETY: The allocation belongs to table and contains NumEntries elements.
        let data = unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*table.0).Table).cast::<MIB_IF_ROW2>(),
                (*table.0).NumEntries as usize,
            )
        };
        let mut next = HashMap::new();
        let mut results = Vec::new();
        for row in data {
            if row.OperStatus != IfOperStatusUp || row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            // SAFETY: Value is the documented u64 representation of NET_LUID_LH.
            let luid = unsafe { row.InterfaceLuid.Value };
            let current = Bytes {
                rx: row.InOctets,
                tx: row.OutOctets,
            };
            let change = delta(self.0.get(&luid).copied(), current);
            next.insert(luid, current);
            results.push(Interface {
                luid,
                name: name(&row.Alias),
                physical: row.InterfaceAndOperStatusFlags._bitfield & 1 != 0,
                bytes: change.unwrap_or_default(),
                valid: change.is_some(),
            });
        }
        self.0 = next;
        results.sort_by_key(|n| (!n.physical, n.luid));
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reset_is_not_a_giant_upload() {
        let before = Bytes { rx: 8, tx: 900 };
        let after = Bytes { rx: 50, tx: 3 };
        assert_eq!(delta(None, after), None);
        assert_eq!(delta(Some(before), after), None);
        assert_eq!(
            delta(Some(before), Bytes { rx: 55, tx: 999 }),
            Some(Bytes { rx: 47, tx: 99 })
        )
    }
}
