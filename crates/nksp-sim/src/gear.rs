//! Machine-generated from the stock GameData by `tools/gen_gear.py` —
//! do not hand-edit. Regenerate: `py tools/parse_gamedata.py game-data &&
//! py tools/gen_gear.py`.
//!
//! Stock landing-leg / retractable-gear / wheel specs (every part with a
//! `ModuleWheelBase`). The M4 landing chunk consumes the LEG entries; the
//! rest are kept for the future rover/wheel work. `crash_tolerance` is
//! None when the cfg omits `crashTolerance` (landing.rs then applies the
//! documented engine-default fallback).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelType {
    /// Fixed/telescoping landing leg (`wheelType = LEG`).
    Leg,
    /// Free-steering retractable gear (`wheelType = FREE`).
    Free,
    /// Fixed non-retracting gear (`wheelType = FIXED`).
    Fixed,
    /// Anything else (future wheel families).
    Other,
}

/// One stock wheel-family part, decoded 1:1 from its cfg.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GearSpec {
    pub name: &'static str,
    pub wheel_type: WheelType,
    /// ModuleWheelDamage.impactTolerance (units pending the
    /// ModuleWheelDamage.cs decompile — PC-only; see landing.rs).
    pub impact_tolerance: f64,
    /// ModuleWheelDamage.stressTolerance.
    pub stress_tolerance: f64,
    /// ModuleWheelSuspension.maximumLoad.
    pub max_load: f64,
    pub spring_ratio: f64,
    pub damper_ratio: f64,
    /// Part-level `crashTolerance` (m/s, KSP impact threshold);
    /// None = cfg omits it.
    pub crash_tolerance: Option<f64>,
}

/// 14 stock wheel-family parts.
pub const GEARS: &[GearSpec] = &[
    GearSpec {
        name: "GearFixed",
        wheel_type: WheelType::Free,
        impact_tolerance: 1000.0,
        stress_tolerance: 2000.0,
        max_load: 8.0,
        spring_ratio: 112.0,
        damper_ratio: 0.3,
        crash_tolerance: Some(125.0),
    },
    GearSpec {
        name: "GearFree",
        wheel_type: WheelType::Free,
        impact_tolerance: 1000.0,
        stress_tolerance: 2000.0,
        max_load: 8.0,
        spring_ratio: 144.0,
        damper_ratio: 1.0,
        crash_tolerance: Some(325.0),
    },
    GearSpec {
        name: "GearLarge",
        wheel_type: WheelType::Free,
        impact_tolerance: 13000.0,
        stress_tolerance: 55000.0,
        max_load: 90.0,
        spring_ratio: 45.0,
        damper_ratio: 7.0,
        crash_tolerance: Some(70.0),
    },
    GearSpec {
        name: "GearMedium",
        wheel_type: WheelType::Free,
        impact_tolerance: 4800.0,
        stress_tolerance: 18000.0,
        max_load: 60.0,
        spring_ratio: 45.0,
        damper_ratio: 7.0,
        crash_tolerance: Some(70.0),
    },
    GearSpec {
        name: "GearSmall",
        wheel_type: WheelType::Free,
        impact_tolerance: 3000.0,
        stress_tolerance: 9000.0,
        max_load: 30.0,
        spring_ratio: 70.0,
        damper_ratio: 7.0,
        crash_tolerance: Some(50.0),
    },
    GearSpec {
        name: "SmallGearBay",
        wheel_type: WheelType::Free,
        impact_tolerance: 2000.0,
        stress_tolerance: 5600.0,
        max_load: 10.0,
        spring_ratio: 60.0,
        damper_ratio: 2.0,
        crash_tolerance: Some(50.0),
    },
    GearSpec {
        name: "landingLeg1",
        wheel_type: WheelType::Leg,
        impact_tolerance: 150.0,
        stress_tolerance: 99999999.0,
        max_load: 20.0,
        spring_ratio: 30.0,
        damper_ratio: 2.2,
        crash_tolerance: Some(12.0),
    },
    GearSpec {
        name: "landingLeg1-2",
        wheel_type: WheelType::Leg,
        impact_tolerance: 600.0,
        stress_tolerance: 99999999.0,
        max_load: 40.0,
        spring_ratio: 33.0,
        damper_ratio: 2.2,
        crash_tolerance: Some(12.0),
    },
    GearSpec {
        name: "miniLandingLeg",
        wheel_type: WheelType::Leg,
        impact_tolerance: 40.0,
        stress_tolerance: 99999999.0,
        max_load: 3.0,
        spring_ratio: 40.0,
        damper_ratio: 2.2,
        crash_tolerance: Some(10.0),
    },
    GearSpec {
        name: "roverWheel1",
        wheel_type: WheelType::Other,
        impact_tolerance: 200.0,
        stress_tolerance: 560.0,
        max_load: 10.0,
        spring_ratio: 28.0,
        damper_ratio: 2.0,
        crash_tolerance: Some(50.0),
    },
    GearSpec {
        name: "roverWheel2",
        wheel_type: WheelType::Other,
        impact_tolerance: 65.0,
        stress_tolerance: 315.0,
        max_load: 8.0,
        spring_ratio: 24.0,
        damper_ratio: 1.0,
        crash_tolerance: Some(20.0),
    },
    GearSpec {
        name: "roverWheel3",
        wheel_type: WheelType::Other,
        impact_tolerance: 800.0,
        stress_tolerance: 3070.0,
        max_load: 60.0,
        spring_ratio: 44.0,
        damper_ratio: 1.0,
        crash_tolerance: Some(150.0),
    },
    GearSpec {
        name: "roverWheelM1-F",
        wheel_type: WheelType::Other,
        impact_tolerance: 100.0,
        stress_tolerance: 250.0,
        max_load: 5.0,
        spring_ratio: 16.0,
        damper_ratio: 1.0,
        crash_tolerance: Some(30.0),
    },
    GearSpec {
        name: "wheelMed",
        wheel_type: WheelType::Other,
        impact_tolerance: 300.0,
        stress_tolerance: 900.0,
        max_load: 30.0,
        spring_ratio: 40.0,
        damper_ratio: 1.0,
        crash_tolerance: Some(100.0),
    },
];

/// Look up a stock wheel-family part by its cfg name.
pub fn by_name(name: &str) -> Option<&'static GearSpec> {
    GEARS.iter().find(|g| g.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gear_count_is_stable() {
        assert_eq!(
            GEARS.len(),
            14,
            "stock wheel-family part count changed — rerun the generator on purpose"
        );
    }

    #[test]
    fn lt1_landing_struts_match_the_cfg() {
        let g = by_name("landingLeg1").expect("LT-1 present");
        assert_eq!(g.wheel_type, WheelType::Leg);
        assert_eq!(g.impact_tolerance, 150.0);
        assert_eq!(g.stress_tolerance, 99999999.0);
        assert_eq!(g.max_load, 20.0);
        assert_eq!(g.spring_ratio, 30.0);
        assert_eq!(g.damper_ratio, 2.2);
        assert_eq!(g.crash_tolerance, Some(12.0));
    }

    #[test]
    fn retractable_gears_are_free_type_with_their_cfg_values() {
        // GearMedium.cfg carries the internal part name "GearSmall"
        // (Squad file-naming drift) — LY-35 Medium Landing Gear.
        let g = by_name("GearSmall").expect("LY-35 present");
        assert_eq!(g.wheel_type, WheelType::Free);
        assert_eq!(g.impact_tolerance, 3000.0);
        assert_eq!(g.stress_tolerance, 9000.0);
        assert_eq!(g.max_load, 30.0);
        assert_eq!(g.spring_ratio, 70.0);
        assert_eq!(g.damper_ratio, 7.0);
    }

    #[test]
    fn every_leg_has_a_crash_tolerance() {
        for g in GEARS.iter().filter(|g| g.wheel_type == WheelType::Leg) {
            assert!(
                g.crash_tolerance.is_some(),
                "{} lost its crashTolerance",
                g.name
            );
        }
    }
}
