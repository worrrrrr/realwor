//! Unit conversion for common physical quantities.

use crate::number::{format_float, Number};
use crate::CalcError;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    Length,
    Mass,
    Time,
    Temperature,
    Area,
    Volume,
    Speed,
    Energy,
    Pressure,
    Data,
    Angle,
}

impl Dimension {
    pub fn name(self) -> &'static str {
        match self {
            Dimension::Length => "length",
            Dimension::Mass => "mass",
            Dimension::Time => "time",
            Dimension::Temperature => "temperature",
            Dimension::Area => "area",
            Dimension::Volume => "volume",
            Dimension::Speed => "speed",
            Dimension::Energy => "energy",
            Dimension::Pressure => "pressure",
            Dimension::Data => "digital information",
            Dimension::Angle => "angle",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitDef {
    pub dimension: Dimension,
    /// SI base units per one unit of this unit.
    pub factor: f64,
    /// Offset applied after scaling (only for temperature).
    pub offset: f64,
    pub symbol: &'static str,
}

fn normalize_key(input: &str) -> String {
    let mut out = String::new();
    for ch in input.trim().to_lowercase().chars() {
        match ch {
            ' ' | '_' | '.' | ',' => {}
            '²' => out.push('2'),
            '³' => out.push('3'),
            'µ' | 'μ' => out.push('u'),
            other => out.push(other),
        }
    }
    out
}

/// Look up a unit by symbol or alias (case-insensitive, spaces ignored).
pub fn lookup_unit(name: &str) -> Option<UnitDef> {
    let key = normalize_key(name);
    use Dimension::*;
    let (dimension, factor, offset, symbol): (Dimension, f64, f64, &'static str) = match key
        .as_str()
    {
        // Length (metre)
        "m" | "meter" | "meters" | "metre" | "metres" => (Length, 1.0, 0.0, "m"),
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => {
            (Length, 1_000.0, 0.0, "km")
        }
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => {
            (Length, 0.01, 0.0, "cm")
        }
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => {
            (Length, 0.001, 0.0, "mm")
        }
        "um" | "micrometer" | "micrometers" | "micron" | "microns" => (Length, 1e-6, 0.0, "µm"),
        "nm" | "nanometer" | "nanometers" | "nanometre" | "nanometres" => (Length, 1e-9, 0.0, "nm"),
        "mi" | "mile" | "miles" => (Length, 1_609.344, 0.0, "mi"),
        "yd" | "yard" | "yards" => (Length, 0.9144, 0.0, "yd"),
        "ft" | "foot" | "feet" => (Length, 0.3048, 0.0, "ft"),
        "in" | "inch" | "inches" => (Length, 0.0254, 0.0, "in"),
        "nmi" | "nauticalmile" | "nauticalmiles" => (Length, 1_852.0, 0.0, "nmi"),
        "au" | "astronomicalunit" | "astronomicalunits" => (Length, 149_597_870_700.0, 0.0, "AU"),
        "ly" | "lightyear" | "lightyears" => (Length, 9.460_730_472_580_8e15, 0.0, "ly"),
        // Mass (kilogram)
        "kg" | "kilogram" | "kilograms" => (Mass, 1.0, 0.0, "kg"),
        "g" | "gram" | "grams" => (Mass, 0.001, 0.0, "g"),
        "mg" | "milligram" | "milligrams" => (Mass, 1e-6, 0.0, "mg"),
        "t" | "tonne" | "tonnes" | "ton" | "tons" => (Mass, 1_000.0, 0.0, "t"),
        "lb" | "lbs" | "pound" | "pounds" => (Mass, 0.453_592_37, 0.0, "lb"),
        "oz" | "ounce" | "ounces" => (Mass, 0.028_349_523_125, 0.0, "oz"),
        "st" | "stone" | "stones" => (Mass, 6.350_293_18, 0.0, "st"),
        // Time (second)
        "s" | "sec" | "secs" | "second" | "seconds" => (Time, 1.0, 0.0, "s"),
        "ms" | "millisecond" | "milliseconds" => (Time, 0.001, 0.0, "ms"),
        "us" | "microsecond" | "microseconds" => (Time, 1e-6, 0.0, "µs"),
        "ns" | "nanosecond" | "nanoseconds" => (Time, 1e-9, 0.0, "ns"),
        "min" | "mins" | "minute" | "minutes" => (Time, 60.0, 0.0, "min"),
        "h" | "hr" | "hrs" | "hour" | "hours" => (Time, 3_600.0, 0.0, "h"),
        "d" | "day" | "days" => (Time, 86_400.0, 0.0, "day"),
        "week" | "weeks" | "wk" => (Time, 604_800.0, 0.0, "week"),
        "month" | "months" => (Time, 2_629_746.0, 0.0, "month"),
        "year" | "years" | "yr" | "yrs" => (Time, 31_557_600.0, 0.0, "year"),
        // Temperature (kelvin); affine conversion
        "k" | "kelvin" | "kelvins" => (Temperature, 1.0, 0.0, "K"),
        "c" | "celsius" | "°c" | "centigrade" => (Temperature, 1.0, 273.15, "°C"),
        "f" | "fahrenheit" | "°f" => (Temperature, 5.0 / 9.0, 459.67 * 5.0 / 9.0, "°F"),
        "r" | "rankine" | "°r" => (Temperature, 5.0 / 9.0, 0.0, "°R"),
        // Area (square metre)
        "m2" | "squaremeter" | "squaremeters" | "sqm" => (Area, 1.0, 0.0, "m²"),
        "km2" | "squarekilometer" | "squarekilometers" | "sqkm" => (Area, 1e6, 0.0, "km²"),
        "cm2" | "squarecentimeter" | "squarecentimeters" | "sqcm" => (Area, 1e-4, 0.0, "cm²"),
        "mm2" | "squaremillimeter" | "squaremillimeters" | "sqmm" => (Area, 1e-6, 0.0, "mm²"),
        "ft2" | "squarefoot" | "squarefeet" | "sqft" => (Area, 0.092_903_04, 0.0, "ft²"),
        "in2" | "squareinch" | "squareinches" | "sqin" => (Area, 0.000_645_16, 0.0, "in²"),
        "yd2" | "squareyard" | "squareyards" | "sqyd" => (Area, 0.836_127_36, 0.0, "yd²"),
        "mi2" | "squaremile" | "squaremiles" | "sqmi" => (Area, 2_589_988.110_336, 0.0, "mi²"),
        "acre" | "acres" => (Area, 4_046.856_422_4, 0.0, "acre"),
        "ha" | "hectare" | "hectares" => (Area, 10_000.0, 0.0, "ha"),
        // Volume (cubic metre)
        "l" | "liter" | "liters" | "litre" | "litres" => (Volume, 0.001, 0.0, "L"),
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => {
            (Volume, 1e-6, 0.0, "mL")
        }
        "m3" | "cubicmeter" | "cubicmeters" | "cubicmetre" | "cubicmetres" => {
            (Volume, 1.0, 0.0, "m³")
        }
        "cm3" | "cubiccentimeter" | "cubiccentimeters" | "cc" => (Volume, 1e-6, 0.0, "cm³"),
        "ft3" | "cubicfoot" | "cubicfeet" => (Volume, 0.028_316_846_592, 0.0, "ft³"),
        "in3" | "cubicinch" | "cubicinches" => (Volume, 0.000_016_387_064, 0.0, "in³"),
        "gal" | "gallon" | "gallons" => (Volume, 0.003_785_411_784, 0.0, "gal (US)"),
        "qt" | "quart" | "quarts" => (Volume, 0.000_946_352_946, 0.0, "qt (US)"),
        "pt" | "pint" | "pints" => (Volume, 0.000_473_176_473, 0.0, "pt (US)"),
        "cup" | "cups" => (Volume, 0.000_236_588_236_5, 0.0, "cup (US)"),
        "floz" | "fluidounce" | "fluidounces" => {
            (Volume, 0.000_029_573_529_562_5, 0.0, "fl oz (US)")
        }
        // Speed (metre per second)
        "m/s" | "mps" | "meterpersecond" | "meterspersecond" | "metrepersecond"
        | "metrespersecond" => (Speed, 1.0, 0.0, "m/s"),
        "km/h" | "kmh" | "kph" | "kmperhour" | "kilometerperhour" | "kilometersperhour"
        | "kilometreperhour" | "kilometresperhour" => (Speed, 1_000.0 / 3_600.0, 0.0, "km/h"),
        "mph" | "mi/h" | "milesperhour" => (Speed, 0.447_04, 0.0, "mph"),
        "knot" | "knots" | "kt" => (Speed, 1_852.0 / 3_600.0, 0.0, "kn"),
        "ft/s" | "fps" | "feetpersecond" | "footpersecond" => (Speed, 0.3048, 0.0, "ft/s"),
        // Energy (joule)
        "j" | "joule" | "joules" => (Energy, 1.0, 0.0, "J"),
        "kj" | "kilojoule" | "kilojoules" => (Energy, 1_000.0, 0.0, "kJ"),
        "cal" | "calorie" | "calories" => (Energy, 4.184, 0.0, "cal"),
        "kcal" | "kilocalorie" | "kilocalories" => (Energy, 4_184.0, 0.0, "kcal"),
        "wh" | "watthour" | "watthours" => (Energy, 3_600.0, 0.0, "Wh"),
        "kwh" | "kilowatthour" | "kilowatthours" => (Energy, 3.6e6, 0.0, "kWh"),
        "ev" | "electronvolt" | "electronvolts" => (Energy, 1.602_176_634e-19, 0.0, "eV"),
        "btu" | "btus" => (Energy, 1_055.055_852_62, 0.0, "BTU"),
        // Pressure (pascal)
        "pa" | "pascal" | "pascals" => (Pressure, 1.0, 0.0, "Pa"),
        "kpa" | "kilopascal" | "kilopascals" => (Pressure, 1_000.0, 0.0, "kPa"),
        "mpa" | "megapascal" | "megapascals" => (Pressure, 1e6, 0.0, "MPa"),
        "bar" | "bars" => (Pressure, 1e5, 0.0, "bar"),
        "mbar" | "millibar" | "millibars" => (Pressure, 100.0, 0.0, "mbar"),
        "atm" | "atmosphere" | "atmospheres" => (Pressure, 101_325.0, 0.0, "atm"),
        "psi" => (Pressure, 6_894.757_293_168, 0.0, "psi"),
        "mmhg" | "torr" => (Pressure, 133.322_387_415, 0.0, "mmHg"),
        // Digital information (byte)
        "bit" | "bits" => (Data, 0.125, 0.0, "bit"),
        "byte" | "bytes" => (Data, 1.0, 0.0, "B"),
        "kb" | "kilobyte" | "kilobytes" => (Data, 1_000.0, 0.0, "kB"),
        "kib" | "kibibyte" | "kibibytes" => (Data, 1_024.0, 0.0, "KiB"),
        "mb" | "megabyte" | "megabytes" => (Data, 1e6, 0.0, "MB"),
        "mib" | "mebibyte" | "mebibytes" => (Data, 1_048_576.0, 0.0, "MiB"),
        "gb" | "gigabyte" | "gigabytes" => (Data, 1e9, 0.0, "GB"),
        "gib" | "gibibyte" | "gibibytes" => (Data, 1_073_741_824.0, 0.0, "GiB"),
        "tb" | "terabyte" | "terabytes" => (Data, 1e12, 0.0, "TB"),
        "tib" | "tebibyte" | "tebibytes" => (Data, 1_099_511_627_776.0, 0.0, "TiB"),
        // Angle (radian)
        "rad" | "radian" | "radians" => (Angle, 1.0, 0.0, "rad"),
        "deg" | "degree" | "degrees" | "°" => (Angle, std::f64::consts::PI / 180.0, 0.0, "°"),
        "grad" | "gradian" | "gradians" | "gon" => {
            (Angle, std::f64::consts::PI / 200.0, 0.0, "grad")
        }
        _ => return None,
    };
    Some(UnitDef {
        dimension,
        factor,
        offset,
        symbol,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conversion {
    pub value: f64,
    pub from: &'static str,
    pub to: &'static str,
    pub dimension: Dimension,
}

impl Conversion {
    pub fn format(&self) -> String {
        format!("{} {}", format_float(self.value), self.to)
    }
}

/// Convert `value` between two units.
pub fn convert(value: Number, from: &str, to: &str) -> Result<Conversion, CalcError> {
    let from_def = lookup_unit(from)
        .ok_or_else(|| CalcError::InvalidUnit(format!("unknown unit '{from}'")))?;
    let to_def =
        lookup_unit(to).ok_or_else(|| CalcError::InvalidUnit(format!("unknown unit '{to}'")))?;
    if from_def.dimension != to_def.dimension {
        return Err(CalcError::UnitMismatch(format!(
            "cannot convert {} ({}) to {} ({})",
            from_def.symbol,
            from_def.dimension.name(),
            to_def.symbol,
            to_def.dimension.name()
        )));
    }
    let base = value.to_f64() * from_def.factor + from_def.offset;
    let out = (base - to_def.offset) / to_def.factor;
    if !out.is_finite() {
        return Err(CalcError::Domain(
            "unit conversion produced a non-finite value".into(),
        ));
    }
    Ok(Conversion {
        value: out,
        from: from_def.symbol,
        to: to_def.symbol,
        dimension: from_def.dimension,
    })
}

/// Split text such as `-10.5 km` into its numeric value and unit string.
pub fn split_quantity(text: &str) -> Option<(Number, String)> {
    let s = text.trim();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let digit_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let mut has_digit = i > digit_start;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        has_digit = has_digit || i > frac_start;
    }
    if !has_digit {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    let number = Number::parse_literal(&s[..i])?;
    let unit = s[i..].trim();
    if unit.is_empty() {
        return None;
    }
    Some((number, unit.to_string()))
}

impl fmt::Display for Conversion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", format_float(self.value), self.to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(value: &str, from: &str, to: &str) -> f64 {
        convert(Number::parse_literal(value).unwrap(), from, to)
            .unwrap()
            .value
    }

    #[test]
    fn length_and_mass() {
        assert!((conv("10", "km", "miles") - 6.213_711_922_373_3).abs() < 1e-10);
        assert!((conv("1", "mile", "km") - 1.609_344).abs() < 1e-12);
        assert!((conv("5", "kg", "lbs") - 11.023_113_109_244).abs() < 1e-9);
        assert!((conv("12", "in", "cm") - 30.48).abs() < 1e-12);
        assert!((conv("100", "m", "yd") - 109.361_329_833_77).abs() < 1e-9);
        let c = convert(Number::int(1), "km", "m").unwrap();
        assert_eq!(c.to, "m");
        assert_eq!(c.dimension, Dimension::Length);
    }

    #[test]
    fn temperature_is_affine() {
        assert!((conv("100", "c", "f") - 212.0).abs() < 1e-10);
        assert!((conv("32", "f", "c")).abs() < 1e-10);
        assert!((conv("-40", "c", "f") + 40.0).abs() < 1e-10);
        assert!((conv("0", "c", "k") - 273.15).abs() < 1e-10);
        assert!((conv("0", "k", "c") + 273.15).abs() < 1e-10);
        assert!((conv("212", "fahrenheit", "celsius") - 100.0).abs() < 1e-10);
        assert!((conv("0", "celsius", "fahrenheit") - 32.0).abs() < 1e-10);
    }

    #[test]
    fn speed_area_volume_energy_data() {
        assert!((conv("10", "m/s", "km/h") - 36.0).abs() < 1e-10);
        assert!((conv("60", "mph", "km/h") - 96.560_64).abs() < 1e-9);
        assert!((conv("1", "m2", "ft2") - 10.763_910_416_7).abs() < 1e-9);
        assert!((conv("1", "acre", "ha") - 0.404_685_642_24).abs() < 1e-12);
        assert!((conv("1", "l", "cm3") - 1_000.0).abs() < 1e-9);
        assert!((conv("1", "gal", "l") - 3.785_411_784).abs() < 1e-12);
        assert!((conv("1", "kwh", "j") - 3_600_000.0).abs() < 1e-9);
        assert!((conv("1", "atm", "psi") - 14.695_948_775_513).abs() < 1e-9);
        assert!((conv("1", "gib", "mb") - 1_073.741_824).abs() < 1e-9);
        assert!((conv("180", "deg", "rad") - std::f64::consts::PI).abs() < 1e-12);
    }

    #[test]
    fn mismatch_and_unknown_units() {
        assert!(matches!(
            convert(Number::int(1), "km", "kg"),
            Err(CalcError::UnitMismatch(_))
        ));
        assert!(matches!(
            convert(Number::int(1), "kg", "furlong"),
            Err(CalcError::InvalidUnit(_))
        ));
    }

    #[test]
    fn normalisation_and_quantity_split() {
        assert_eq!(lookup_unit("Kilometers").unwrap().symbol, "km");
        assert_eq!(lookup_unit("square feet").unwrap().symbol, "ft²");
        assert_eq!(lookup_unit("°C").unwrap().symbol, "°C");
        assert_eq!(lookup_unit("km per hour").unwrap().symbol, "km/h");
        let (v, u) = split_quantity("-10.5 km").unwrap();
        assert_eq!(v, Number::parse_literal("-10.5").unwrap());
        assert_eq!(u, "km");
        let (v, u) = split_quantity("1.5e3 m").unwrap();
        assert_eq!(v.to_f64(), 1500.0);
        assert_eq!(u, "m");
        assert!(split_quantity("km").is_none());
    }
}
