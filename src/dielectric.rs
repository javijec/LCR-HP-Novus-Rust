//! SI conversion; the original VI contains a geometry-dependent Cte formula.
use std::f64::consts::PI;
const EPSILON_0: f64 = 8.854_187_817_6e-12;
#[derive(Debug, Clone, Copy)]
pub enum Geometry { Circular { diameter_mm: f64 }, Rectangular { side1_mm: f64, side2_mm: f64 }, Other { area_mm2: f64 } }
fn positive(x: f64) -> bool { x.is_finite() && x > 0.0 }
impl Geometry {
    pub fn area_m2(self) -> Result<f64, &'static str> {
        let a = match self {
            Self::Circular { diameter_mm } if positive(diameter_mm) => PI * (diameter_mm * 0.5e-3).powi(2),
            Self::Rectangular { side1_mm, side2_mm } if positive(side1_mm) && positive(side2_mm) => side1_mm * side2_mm * 1e-6,
            Self::Other { area_mm2 } if positive(area_mm2) => area_mm2 * 1e-6,
            _ => return Err("geometria invalida"),
        };
        if positive(a) { Ok(a) } else { Err("area invalida") }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Dielectric { pub epsilon_real: f64, pub tan_delta: f64, pub epsilon_loss: f64 }
pub fn calculate(geometry: Geometry, thickness_mm: f64, capacitance_f: f64, tan_delta: f64) -> Result<Dielectric, &'static str> {
    if !positive(thickness_mm) || !positive(capacitance_f) || !tan_delta.is_finite() { return Err("medicion o espesor invalidos"); }
    let epsilon_real = capacitance_f * (thickness_mm * 1e-3) / (EPSILON_0 * geometry.area_m2()?);
    let epsilon_loss = epsilon_real * tan_delta;
    if !positive(epsilon_real) || !epsilon_loss.is_finite() { return Err("resultado no finito"); }
    Ok(Dielectric { epsilon_real, tan_delta, epsilon_loss })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn vacuum() { let d = calculate(Geometry::Other { area_mm2: 100.0 }, 1.0, EPSILON_0 * 0.0001 / 0.001, 0.01).unwrap(); assert!((d.epsilon_real - 1.0).abs() < 1e-12); assert!((d.epsilon_loss - 0.01).abs() < 1e-12); }
    #[test] fn negative_dimensions_rejected() { assert!(Geometry::Rectangular { side1_mm: -1.0, side2_mm: -1.0 }.area_m2().is_err()); }
    #[test] fn zero_thickness_rejected() { assert!(calculate(Geometry::Other { area_mm2: 1.0 }, 0.0, 1e-12, 0.1).is_err()); }
}
