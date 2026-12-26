// В релизе на Windows — без лишнего окна консоли.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    fairsave_lib::run()
}
