//! Proposed offline thermal sweep, not a verified reproduction of LabVIEW timing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase { Heating, Hold, Cooling }
impl Phase {
    pub fn label(self) -> &'static str { match self { Self::Heating => "heating", Self::Hold => "hold", Self::Cooling => "cooling" } }
}
#[derive(Debug, Clone, Copy)]
pub struct Point { pub phase: Phase, pub temperature_c: f64, pub elapsed_min: f64 }
#[derive(Debug, Clone, Copy)]
pub struct Profile {
    pub minimum_c: f64, pub maximum_c: f64, pub step_c: f64,
    pub heating_c_min: f64, pub cooling_c_min: f64, pub hold_min: f64,
}
impl Profile {
    pub fn points(self) -> Result<Vec<Point>, &'static str> {
        let values = [self.minimum_c,self.maximum_c,self.step_c,self.heating_c_min,self.cooling_c_min,self.hold_min];
        if values.iter().any(|v| !v.is_finite()) || self.maximum_c <= self.minimum_c || self.step_c <= 0.0 ||
            self.heating_c_min <= 0.0 || self.cooling_c_min <= 0.0 || self.hold_min < 0.0 { return Err("perfil invalido"); }
        let span = self.maximum_c-self.minimum_c;
        let n = (span / self.step_c).ceil();
        if !n.is_finite() || n > 10000.0 || !((span/self.heating_c_min + self.hold_min + span/self.cooling_c_min).is_finite()) { return Err("perfil demasiado grande"); }
        let mut temperatures = vec![self.minimum_c];
        for i in 1..n as usize {
            let t = self.minimum_c + i as f64*self.step_c;
            if t > *temperatures.last().unwrap() && t < self.maximum_c { temperatures.push(t); }
        }
        temperatures.push(self.maximum_c);
        let mut points = Vec::new();
        for &t in &temperatures { points.push(Point { phase: Phase::Heating, temperature_c:t, elapsed_min:(t-self.minimum_c)/self.heating_c_min }); }
        let end_heat = span/self.heating_c_min;
        if self.hold_min > 0.0 { points.push(Point { phase: Phase::Hold, temperature_c:self.maximum_c, elapsed_min:end_heat+self.hold_min }); }
        for &t in temperatures.iter().rev().skip(1) {
            points.push(Point { phase: Phase::Cooling, temperature_c:t, elapsed_min:end_heat+self.hold_min+(self.maximum_c-t)/self.cooling_c_min });
        }
        Ok(points)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn cycle() {
        let p = Profile { minimum_c:25.0,maximum_c:30.0,step_c:2.0,heating_c_min:1.0,cooling_c_min:2.0,hold_min:10.0 }.points().unwrap();
        assert_eq!(p.iter().map(|v|v.temperature_c).collect::<Vec<_>>(),vec![25.,27.,29.,30.,30.,29.,27.,25.]);
        assert_eq!(p.last().unwrap().elapsed_min,17.5);
        assert_eq!(p[4].phase,Phase::Hold);
    }
}
