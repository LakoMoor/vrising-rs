//! 1:1 `ProjectM.CastleBuilding.CastleHeartHelpers` recovered from `VRising_Server/GameAssembly.dll`.
//!
//! Ghidra 12.2 VA evidence:
//! - `CastleHeartHelpers.GetClaimReason` (`0x18825b030`)
//! - `CastleHeartHelpers.CanClaim` (`0x18825b230`)
//! - `CastleHeartHelpers.CharacterMeetsCosts` (`0x18825b470`)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ClaimReason {
    None = 0,
    Decaying = 1,
    TimeRestricted = 2,
    Always = 3,
    AlreadyOwned = 4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CastleHeartState {
    /// `@ 0x00`: bit 3 (`0x08`) = protected / unclaimable flag.
    pub flags: u8,
    /// `@ 0x01`: `1` = decaying.
    pub is_decaying: bool,
    /// `@ 0x5c`: owning user entity id.
    pub owner_entity: u64,
    /// `@ 0x64`: `0` when active owner matches.
    pub owner_lock_state: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CastleRaidSettings {
    /// `@ 0x56b`: `2` = PvP castle raid/claim enabled.
    pub pvp_raid_mode: u8,
    /// `@ 0x569`: `1` = Always, `2` = TimeRestricted.
    pub claim_mode: u8,
    pub within_raid_window: bool,
}

/// Exact `CastleHeartHelpers.GetClaimReason` (`0x18825b030`).
pub fn get_claim_reason(
    heart: &CastleHeartState,
    settings: &CastleRaidSettings,
    requester_entity: u64,
) -> ClaimReason {
    if (heart.flags & 0x08) != 0 {
        return ClaimReason::None;
    }
    if heart.is_decaying {
        return ClaimReason::Decaying;
    }
    if heart.owner_lock_state == 0 && heart.owner_entity == requester_entity {
        return ClaimReason::AlreadyOwned;
    }
    if settings.pvp_raid_mode == 2 {
        if settings.claim_mode == 1 {
            return ClaimReason::Always;
        }
        if settings.claim_mode == 2 {
            return ClaimReason::TimeRestricted;
        }
    }
    ClaimReason::None
}

/// Exact `CastleHeartHelpers.CanClaim` (`0x18825b230`).
pub fn can_claim(
    heart: &CastleHeartState,
    settings: &CastleRaidSettings,
    requester_entity: u64,
) -> bool {
    match get_claim_reason(heart, settings, requester_entity) {
        ClaimReason::None => false,
        ClaimReason::TimeRestricted => settings.within_raid_window,
        ClaimReason::Decaying | ClaimReason::Always | ClaimReason::AlreadyOwned => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn castle_heart_claim_matches_ghidra_0x18825b030_and_0x18825b230() {
        let mut heart = CastleHeartState {
            flags: 0,
            is_decaying: false,
            owner_entity: 1001,
            owner_lock_state: 0,
        };
        let settings = CastleRaidSettings {
            pvp_raid_mode: 2,
            claim_mode: 2,
            within_raid_window: false,
        };
        assert_eq!(
            get_claim_reason(&heart, &settings, 1001),
            ClaimReason::AlreadyOwned
        );
        assert!(can_claim(&heart, &settings, 1001));

        assert_eq!(
            get_claim_reason(&heart, &settings, 2002),
            ClaimReason::TimeRestricted
        );
        assert!(!can_claim(&heart, &settings, 2002));

        let open_window = CastleRaidSettings {
            within_raid_window: true,
            ..settings
        };
        assert!(can_claim(&heart, &open_window, 2002));

        heart.is_decaying = true;
        assert_eq!(
            get_claim_reason(&heart, &settings, 2002),
            ClaimReason::Decaying
        );
        assert!(can_claim(&heart, &settings, 2002));

        heart.flags = 0x08;
        assert_eq!(get_claim_reason(&heart, &settings, 2002), ClaimReason::None);
        assert!(!can_claim(&heart, &settings, 2002));
    }
}
