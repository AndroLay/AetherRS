//! The order of the files in a tab.

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::UI::Shell::{SORT_ASCENDING, SORT_DESCENDING, SORTCOLUMN};
use windows::core::GUID;

use crate::files::state::FmWin;
use crate::files::win::{fm_active, fm_folder_view};

pub(crate) fn fm_apply_sort(w: &mut FmWin) {
    let Some(t) = fm_active(w) else { return };
    if t.sort.col < 0 {
        return;
    }
    let Some(fv) = fm_folder_view(t) else { return };
    let sc = SORTCOLUMN {
        propkey: fm_sort_key(t.sort.col),
        direction: if t.sort.desc { SORT_DESCENDING } else { SORT_ASCENDING },
    };
    let _ = unsafe { fv.SetSortColumns(&[sc]) };
}

/// Sort column property keys: 0 name, 1 date modified, 2 size, 3 type.
/// GUIDs and pids from propkey.h are written locally because the EnhancedStorage feature is not enabled in Cargo.toml.
pub(crate) fn fm_sort_key(col: i32) -> PROPERTYKEY {
    let fmtid = GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac);
    let pid = match col {
        1 => 14, // PKEY_DateModified
        2 => 12, // PKEY_Size
        3 => 4,  // PKEY_ItemTypeText
        _ => 10, // PKEY_ItemNameDisplay
    };
    PROPERTYKEY { fmtid, pid }
}
