//! Only simulation is implemented. No hardware commands or oven writes.
#[derive(Debug, Clone, Copy)]
pub struct RawMeasurement { pub capacitance_f: f64, pub tan_delta: f64 }
pub trait LcrMeter { fn measure(&mut self, frequency_hz: f64) -> Result<RawMeasurement, &'static str>; }
#[derive(Debug)]
pub struct SimulatedLcr;
impl LcrMeter for SimulatedLcr {
    fn measure(&mut self, frequency_hz: f64) -> Result<RawMeasurement, &'static str> {
        if !frequency_hz.is_finite() || frequency_hz <= 0.0 { return Err("frecuencia invalida"); }
        Ok(RawMeasurement { capacitance_f: 100e-12 / (1.0 + 0.05 * (frequency_hz / 1000.0).log10().abs()), tan_delta: 0.02 })
    }
}

/// Parses the three fields returned by the HP Fetch routine.
/// The status meaning is not established by the exported VI; nonzero is rejected
/// conservatively rather than silently accepting potentially invalid data.
pub fn parse_hp_fetch(s: &str) -> Result<RawMeasurement, &'static str> {
    let mut fields = s.trim().split(',');
    let cp: f64 = fields.next().ok_or("falta Cp")?.trim().parse().map_err(|_| "Cp invalido")?;
    let d: f64 = fields.next().ok_or("falta D")?.trim().parse().map_err(|_| "D invalido")?;
    let status: i32 = fields.next().ok_or("falta estado")?.trim().parse().map_err(|_| "estado invalido")?;
    if fields.next().is_some() || !cp.is_finite() || !d.is_finite() || status != 0 {
        return Err("respuesta HP no validada");
    }
    Ok(RawMeasurement { capacitance_f: cp, tan_delta: d })
}
#[cfg(test)]
mod fetch_tests {
    use super::*;
    #[test] fn parses() { let m = parse_hp_fetch("1.23E-10, 0.02, 0\r\n").unwrap(); assert_eq!(m.capacitance_f,1.23e-10); assert_eq!(m.tan_delta,0.02); }
    #[test] fn rejects() { assert!(parse_hp_fetch("1,2,1").is_err()); assert!(parse_hp_fetch("1,2").is_err()); assert!(parse_hp_fetch("NaN,2,0").is_err()); }
}
