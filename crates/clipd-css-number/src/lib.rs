//! Only the formatting interface used by cssparser. Ryū preserves round trips
//! for both float widths, including small numbers serialized with an exponent.
use std::fmt;

pub struct Notation {
    pub decimal_point: bool,
    pub scientific: bool,
}

pub fn write(dest: &mut impl fmt::Write, value: impl ryu::Float) -> Result<Notation, fmt::Error> {
    let mut buffer = ryu::Buffer::new();
    let number = buffer.format(value);
    // cssparser adds its own decimal marker when a numeric token must stay
    // distinct from an integer token.
    let css = number.strip_suffix(".0").unwrap_or(number);
    dest.write_str(css)?;
    Ok(Notation {
        decimal_point: css.contains('.'),
        scientific: css.contains(['e', 'E']),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_css_token_shape() {
        for (value, expected) in [(0.5_f32, "0.5"), (-0., "-0"), (42., "42"), (0.1, "0.1")] {
            let mut output = String::new();
            let flags = write(&mut output, value).unwrap();
            assert_eq!(output, expected);
            assert_eq!(flags.decimal_point, expected.contains('.'));
            assert!(!flags.scientific);
        }
    }

    #[test]
    fn exponential_values_retain_precision() {
        for value in [f64::MIN_POSITIVE, f64::MAX, -1.2345678901234e-50] {
            let mut output = String::new();
            let flags = write(&mut output, value).unwrap();
            assert!(flags.scientific);
            assert_eq!(flags.decimal_point, output.contains('.'));
            assert_eq!(output.parse::<f64>().unwrap(), value);
        }
    }

    #[test]
    fn propagates_write_failure() {
        struct Full;
        impl fmt::Write for Full {
            fn write_str(&mut self, _: &str) -> fmt::Result {
                Err(fmt::Error)
            }
        }
        assert!(write(&mut Full, 1.5).is_err());
    }
}
