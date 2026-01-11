use std::ops::Deref;

use bevy_color::{ColorCurve, Mix};

mod gnuplot;
mod spectral;

#[derive(Debug, Clone)]
pub struct ColorScheme<T>(ColorCurve<T>);

mod macros {
    #[macro_export]
    macro_rules! create_color_array {
        ($array:ident[$n:literal] of $color_type:ty[4]) => {{
            let array: &[u8; $n] = &$array;
            let mut result = [<$color_type>::new(0.0, 0.0, 0.0, 0.0); $n / 4];
            let mut i = 0;
            while i < $n / 4 {
                result[i] = <$color_type>::new(
                    array[i + 0] as f32 / 256.0,
                    array[i + 1] as f32 / 256.0,
                    array[i + 2] as f32 / 256.0 * 360.0,
                    array[i + 3] as f32 / 256.0,
                );
                i += 1;
            }
            result
        }};
    }
}

impl<T> ColorScheme<T> {
    pub fn new(colors: impl IntoIterator<Item = T>) -> Option<Self>
    where
        T: Mix + Clone,
    {
        Some(Self(ColorCurve::new(colors).ok()?))
    }

    fn new_unchecked(colors: impl IntoIterator<Item = T>) -> Self
    where
        T: Mix + Clone,
    {
        Self(unsafe { ColorCurve::new(colors).unwrap_unchecked() })
    }
}

impl<T> Deref for ColorScheme<T> {
    type Target = ColorCurve<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
