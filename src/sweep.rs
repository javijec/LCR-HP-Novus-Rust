//! Proposed logarithmic grid; exact original decade algorithm not yet verified.
pub fn frequencies(start_hz: f64, end_hz: f64, points_per_decade: u32) -> Result<Vec<f64>, &'static str> {
    if !start_hz.is_finite() || !end_hz.is_finite() || start_hz <= 0.0 || end_hz < start_hz || points_per_decade == 0 { return Err("barrido invalido"); }
    if start_hz == end_hz { return Ok(vec![start_hz]); }
    let decades = end_hz.log10() - start_hz.log10();
    let n = (decades * f64::from(points_per_decade)).ceil();
    if n > 100_000.0 { return Err("demasiados puntos"); }
    let mut result = vec![start_hz];
    for i in 1..(n as usize) {
        let f = 10_f64.powf(start_hz.log10() + i as f64 / f64::from(points_per_decade));
        if f > *result.last().unwrap() && f < end_hz { result.push(f); }
    }
    result.push(end_hz);
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn decade() { let x=frequencies(100.0,1000.0,10).unwrap(); assert_eq!(x.len(),11); assert_eq!(x[0],100.0); assert_eq!(x[10],1000.0); assert!(x.windows(2).all(|w|w[0]<w[1])); }
    #[test] fn invalid() { assert!(frequencies(0.0,1000.0,10).is_err()); }
}
