//! Real KSP1 part statistics, generated from the stock GameData
//! (game-data-index/parts.json) by tools/gen_part_stats.py.
//! Regenerate: py tools/parse_gamedata.py && py tools/gen_part_stats.py

#[derive(Clone, Copy, Debug)]
pub struct EngineStats {
    pub name: &'static str,
    pub dry_mass_t: f64,
    pub max_thrust_n: f64,
    pub sl_isp_s: f64,
    pub vac_isp_s: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct TankStats {
    pub name: &'static str,
    pub dry_mass_t: f64,
    pub propellant_kg: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct PodStats {
    pub name: &'static str,
    pub dry_mass_t: f64,
}

pub const MK1_POD: PodStats = PodStats {
    name: "Mk1 Command Pod",
    dry_mass_t: 0.8,
};
pub const RELIANT: EngineStats = EngineStats {
    name: "LV-T30 \"Reliant\"",
    dry_mass_t: 1.25,
    max_thrust_n: 240000.0,
    sl_isp_s: 265.0,
    vac_isp_s: 310.0,
};
pub const SKIPPER: EngineStats = EngineStats {
    name: "RE-I5 \"Skipper\"",
    dry_mass_t: 3.0,
    max_thrust_n: 650000.0,
    sl_isp_s: 280.0,
    vac_isp_s: 320.0,
};
pub const POODLE: EngineStats = EngineStats {
    name: "RE-L10 \"Poodle\"",
    dry_mass_t: 1.75,
    max_thrust_n: 250000.0,
    sl_isp_s: 90.0,
    vac_isp_s: 350.0,
};
pub const MAST: EngineStats = EngineStats {
    name: "RE-M3 \"Mainsail\"",
    dry_mass_t: 6.0,
    max_thrust_n: 1500000.0,
    sl_isp_s: 285.0,
    vac_isp_s: 310.0,
};
pub const WOLFHOUND: EngineStats = EngineStats {
    name: "RE-J10 \"Wolfhound\"",
    dry_mass_t: 3.3,
    max_thrust_n: 375000.0,
    sl_isp_s: 70.0,
    vac_isp_s: 380.0,
};
pub const CHEETAH: EngineStats = EngineStats {
    name: "LV-T91 \"Cheetah\"",
    dry_mass_t: 1.0,
    max_thrust_n: 125000.0,
    sl_isp_s: 150.0,
    vac_isp_s: 355.0,
};
pub const X200_32: TankStats = TankStats {
    name: "Rockomax X200-32",
    dry_mass_t: 2.0,
    propellant_kg: 3200.0,
};
pub const JUMBO_64: TankStats = TankStats {
    name: "Rockomax Jumbo-64",
    dry_mass_t: 4.0,
    propellant_kg: 6400.0,
};
pub const S3_14400: TankStats = TankStats {
    name: "Kerbodyne S3-14400 Fuel Tank",
    dry_mass_t: 9.0,
    propellant_kg: 14400.0,
};
pub const S3_7200: TankStats = TankStats {
    name: "Kerbodyne S3-7200 Fuel Tank",
    dry_mass_t: 4.5,
    propellant_kg: 7200.0,
};
pub const S3_3600: TankStats = TankStats {
    name: "Kerbodyne S3-3600 Fuel Tank",
    dry_mass_t: 2.25,
    propellant_kg: 3600.0,
};
pub const TD18: TankStats = TankStats {
    name: "TD-18 Decoupler",
    dry_mass_t: 0.09,
    propellant_kg: 0.0,
};
pub const MK16: TankStats = TankStats {
    name: "Mk16 Parachute",
    dry_mass_t: 0.1,
    propellant_kg: 0.0,
};
pub const TAILFIN: TankStats = TankStats {
    name: "Tail Fin",
    dry_mass_t: 0.125,
    propellant_kg: 0.0,
};
