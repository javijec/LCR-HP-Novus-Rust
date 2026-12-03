//! Offline helpers and extracted constants. No serial port is opened and no register is written.
//! Addresses and scale interpretation must be confirmed against the actual controller.
pub const DEFAULT_PORT: &str = "COM3";
pub const DECIMAL_REGISTER_CANDIDATE: u16 = 30;
pub const TEMPERATURE_REGISTER_CANDIDATE: u16 = 1;
pub const SETPOINT_REGISTER_CANDIDATE: u16 = 0;
pub const POWER_REGISTER_CANDIDATE: u16 = 2;
pub const PROGRAM_ADDRESS_CANDIDATES: &[u16] = &[14,71,280,500,320,501,321,502,322,503,300];
pub const RUN_ADDRESS_CANDIDATES: &[u16] = &[47,72];

/// Matches the four cases exported in Leer Temperatura / SetPoint / Potencia.
pub fn decode_unsigned(raw: u16, scale_selector: u16) -> f64 {
    let divisor = match scale_selector { 1 => 100.0, 2 => 10.0, 3 => 1.0, _ => 1000.0 };
    f64::from(raw) / divisor
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn scales() {
        assert_eq!(decode_unsigned(250,2),25.0);
        assert_eq!(decode_unsigned(250,3),250.0);
        assert_eq!(decode_unsigned(250,1),2.5);
        assert_eq!(decode_unsigned(250,0),0.25);
    }
}
