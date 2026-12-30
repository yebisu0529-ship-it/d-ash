// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Popup menus of Windows, made from the entries of the interface. Windows runs them in a loop of its own, in which the
//! player goes on.

use crate::ui::actions::Command;
use crate::ui::menu::{Entry, Item, Mark, Menu};
use crate::window;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCSTR, PWSTR, Result, w};

thread_local! {
    /// Which entry of an open menu a single key stands for: the menu, the key, and the place in the menu.
    static LETTERS: RefCell<Vec<(HMENU, char, u32)>> = const { RefCell::new(Vec::new()) };
}

/// Ask Windows for dark menus. The functions have no names, only numbers in `uxtheme.dll`; without them the menus are
/// light.
pub fn prefer_dark() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    const FORCE_DARK: i32 = 2;
    unsafe {
        let Ok(library) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
            return;
        };
        let numbered = |number: usize| GetProcAddress(library, PCSTR(number as *const u8));
        if let (Some(set), Some(flush)) = (numbered(SET_PREFERRED_APP_MODE), numbered(FLUSH_MENU_THEMES)) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            set(FORCE_DARK);
            flush();
        }
    }
}

/// A menu of Windows and what its entries stand for. Gone with everything in it when dropped.
struct Popup {
    menu: HMENU,
    /// An entry has the number of its place here, counted from 1.
    commands: Vec<Command>,
}

impl Popup {
    fn new(entries: &[Entry]) -> Result<Popup> {
        let mut popup = Popup { menu: unsafe { CreatePopupMenu()? }, commands: Vec::new() };
        popup.fill(popup.menu, entries)?;
        Ok(popup)
    }

    fn fill(&mut self, menu: HMENU, entries: &[Entry]) -> Result<()> {
        for (place, entry) in (0..).zip(entries) {
            let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, ..Default::default() };
            let text = match entry {
                Entry::Line => {
                    (info.fMask, info.fType) = (MIIM_FTYPE, MFT_SEPARATOR);
                    String::new()
                }
                Entry::Item(Item { text, keys, mark, possible, command }) => {
                    self.commands.push(*command);
                    info.fMask = MIIM_STRING | MIIM_ID | MIIM_STATE | MIIM_FTYPE;
                    info.wID = self.commands.len() as u32;
                    info.fType = if *mark == Mark::Dot { MFT_RADIOCHECK } else { MFT_STRING };
                    info.fState = if *mark == Mark::None { MFS_UNCHECKED } else { MFS_CHECKED }
                        | if *possible { MFS_ENABLED } else { MFS_DISABLED };
                    let mut letters = keys.chars();
                    if let (Some(letter), None, true) = (letters.next(), letters.next(), *possible) {
                        LETTERS.with_borrow_mut(|known| known.push((menu, letter, place)));
                    }
                    if keys.is_empty() { shown(text) } else { format!("{}\t{}", shown(text), shown(keys)) }
                }
                Entry::Sub { text, entries } => {
                    let sub = unsafe { CreatePopupMenu()? };
                    info.fMask = MIIM_STRING | MIIM_SUBMENU | MIIM_STATE;
                    info.hSubMenu = sub;
                    info.fState = if entry.is_possible() { MFS_ENABLED } else { MFS_DISABLED };
                    let filled = self.fill(sub, entries);
                    if filled.is_err() {
                        let _ = unsafe { DestroyMenu(sub) };
                        return filled;
                    }
                    shown(text)
                }
            };
            let text = HSTRING::from(text);
            info.dwTypeData = PWSTR(text.as_ptr() as *mut u16);
            unsafe { InsertMenuItemW(menu, place, true, &info)? };
        }
        Ok(())
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        LETTERS.with_borrow_mut(Vec::clear);
        // The menus inside go with it.
        let _ = unsafe { DestroyMenu(self.menu) };
    }
}

/// A single ampersand would vanish and underline the letter after it.
fn shown(text: &str) -> String {
    text.replace('&', "&&").replace('\t', " ")
}

/// Open a menu at its place in `hwnd` and wait until something is chosen or the menu is closed. The player must not be
/// borrowed meanwhile, because it goes on working.
pub fn choose(hwnd: HWND, menu: &Menu, scale: f32) -> Option<Command> {
    let popup = match Popup::new(&menu.entries) {
        Ok(popup) => popup,
        Err(e) => {
            crate::log::error(&format!("the menu could not be made: {e}"));
            return None;
        }
    };
    let mut at = POINT { x: (menu.at.x * scale).round() as i32, y: (menu.at.y * scale).round() as i32 };
    let across = if menu.leftwards { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
    let down = if menu.upwards { TPM_BOTTOMALIGN } else { TPM_TOPALIGN };
    let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | across | down;
    let chosen = window::while_modal(hwnd, || unsafe {
        let _ = ClientToScreen(hwnd, &mut at);
        TrackPopupMenuEx(popup.menu, flags.0, at.x, at.y, hwnd, None)
    });
    popup.commands.get((chosen.0 as usize).checked_sub(1)?).copied()
}

/// The menu that is open on the desktop of this thread. Waits until there is one.
pub fn on_screen(patience: Duration) -> Option<HWND> {
    let begun = Instant::now();
    while begun.elapsed() < patience {
        if let Ok(menu) = unsafe { FindWindowW(w!("#32768"), None) }
            && unsafe { IsWindowVisible(menu) }.as_bool()
        {
            return Some(menu);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// A letter was typed in an open menu. The key that does something in the player does the same here.
pub fn typed(wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let letter = char::from_u32(wparam.0 as u32 & 0xffff)?.to_ascii_uppercase();
    let menu = HMENU(lparam.0 as *mut _);
    let is_it = |known: &&(HMENU, char, u32)| known.0 == menu && known.1 == letter;
    let place = LETTERS.with_borrow(|known| known.iter().find(is_it).map(|(.., place)| *place))?;
    Some(LRESULT((MNC_EXECUTE << 16 | place) as isize))
}

/// What somebody does with a menu on a hidden desktop.
#[cfg(test)]
pub mod testing {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_RETURN};

    /// The menu that opens. The first one after the start of Windows can take long.
    pub fn open_menu() -> HWND {
        on_screen(Duration::from_secs(60)).expect("no menu has opened")
    }

    pub fn press(menu: HWND, key: VIRTUAL_KEY) {
        unsafe { PostMessageW(Some(menu), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(0)) }.unwrap();
    }

    /// Go to an entry with the arrows and choose it. Where they begin depends on the mouse of the person at the PC: the
    /// entry under it is chosen already, although the menu cannot be seen there.
    pub fn choose_entry(menu: HWND, place: u32) {
        let entries = unsafe { SendMessageW(menu, MN_GETHMENU, None, None) };
        let is_chosen = || {
            let state = unsafe { GetMenuState(HMENU(entries.0 as *mut _), place, MF_BYPOSITION) };
            state & MF_HILITE.0 != 0
        };
        let begun = Instant::now();
        while !is_chosen() {
            assert!(begun.elapsed() < Duration::from_secs(20), "the arrows do not reach entry {place}");
            press(menu, VK_DOWN);
            std::thread::sleep(Duration::from_millis(20));
        }
        press(menu, VK_RETURN);
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{choose_entry, open_menu, press};
    use super::*;
    use crate::hidden::{on_hidden_desktop, on_this_desktop};
    use crate::ui::scene::Point;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

    fn item(text: &str, keys: &str, command: Command) -> Entry {
        let (text, keys) = (text.to_string(), keys.to_string());
        Entry::Item(Item { text, keys, mark: Mark::None, possible: true, command })
    }

    fn example() -> Menu {
        let grey = Entry::Item(Item {
            text: "grey".into(),
            keys: String::new(),
            mark: Mark::Tick,
            possible: false,
            command: Command::Stop,
        });
        let entries = vec![
            grey,
            item("A & B", "O", Command::Open),
            Entry::Line,
            Entry::Sub { text: "more".into(), entries: vec![item("inside", "", Command::Quit)] },
        ];
        Menu { entries, at: Point::new(100.0, 100.0), leftwards: false, upwards: false }
    }

    #[test]
    fn a_menu_has_the_texts_marks_and_numbers_of_its_entries() {
        let popup = Popup::new(&example().entries).unwrap();
        let count = unsafe { GetMenuItemCount(Some(popup.menu)) };
        assert_eq!((count, popup.commands.len()), (4, 3));
        let mut text = [0u16; 64];
        let length = unsafe { GetMenuStringW(popup.menu, 1, Some(&mut text), MF_BYPOSITION) } as usize;
        assert_eq!(String::from_utf16_lossy(&text[..length]), "A && B\tO");
        let state = |place: u32| unsafe { GetMenuState(popup.menu, place, MF_BYPOSITION) };
        assert!(state(0) & MF_GRAYED.0 != 0 && state(0) & MF_CHECKED.0 != 0);
        assert!(state(1) & MF_GRAYED.0 == 0);
        assert!(!unsafe { GetSubMenu(popup.menu, 3) }.is_invalid());
    }

    /// Open the example on a desktop that nobody sees, and let somebody do this with it.
    fn answer(viewer: impl FnOnce(HWND) + Send + 'static) -> Option<Command> {
        on_hidden_desktop(move || {
            let window = crate::window::Window::create(None).unwrap();
            window.show(false);
            let viewer = on_this_desktop(move || viewer(open_menu()));
            let chosen = choose(window.hwnd, &example(), 1.0);
            viewer.join().unwrap();
            chosen
        })
    }

    #[test]
    fn what_is_chosen_in_a_real_menu_comes_back() {
        assert_eq!(answer(|menu| press(menu, VK_ESCAPE)), None);
        assert_eq!(answer(|menu| choose_entry(menu, 1)), Some(Command::Open));
    }

    #[test]
    fn a_letter_that_is_a_key_of_the_player_chooses_its_entry() {
        let typed = |menu| unsafe { PostMessageW(Some(menu), WM_CHAR, WPARAM('o' as usize), LPARAM(0)) };
        assert_eq!(answer(move |menu| typed(menu).unwrap()), Some(Command::Open));
    }
}
