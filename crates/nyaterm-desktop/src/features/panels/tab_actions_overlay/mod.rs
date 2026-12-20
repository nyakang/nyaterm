mod helpers;
mod policy;
use compact::CompactTabActionsMenuState;
use helpers::{TAB_ACTIONS_MENU_WIDTH, clamp_tab_actions_position};
use policy::{TabActionMenuGroup, TabActionPolicy, TabActionPolicyInput, TabSessionCapability};

mod compact;
mod overlay;
mod start;

#[cfg(test)]
mod layout_tests;
