use super::{EvaluationError, EvaluationMatrix, Result, two_sum};

// The palette matrices are affine, so the first three rows carry XYZ and the
// fourth row of the blend is [0, 0, 0, sum(weights)].
#[derive(Default)]
pub(super) struct SkinBlend {
    columns: [[SkinSum; 3]; 4],
    weight: SkinSum,
}

impl SkinBlend {
    pub(super) fn add_joint(&mut self, matrix: &EvaluationMatrix, weight: f64) {
        if weight == 0.0 {
            return;
        }
        for (out, column) in self.columns.iter_mut().zip(matrix) {
            for (sum, &coefficient) in out.iter_mut().zip(column) {
                sum.add_product(weight, coefficient);
            }
        }
        self.weight.add(weight);
    }

    pub(super) fn positions(
        &self,
        inverse: Option<&EvaluationMatrix>,
        position: [f64; 3],
    ) -> Result<([f64; 3], [f64; 3])> {
        let mut world = [SkinSum::default(); 3];
        for (column, coordinate) in self.columns[..3].iter().zip(position) {
            for (sum, coefficient) in world.iter_mut().zip(column) {
                sum.add_scaled(coefficient, coordinate);
            }
        }
        // The input point has W = 1, so add the translation without a product.
        for (sum, translation) in world.iter_mut().zip(&self.columns[3]) {
            sum.add_scaled(translation, 1.0);
        }
        let mut world_point = [0.0; 3];
        for (out, sum) in world_point.iter_mut().zip(&world) {
            *out = sum.rounded("world position evaluation")?;
        }
        let Some(inverse) = inverse else {
            return Ok((world_point, world_point));
        };
        // Keep both parts of each coordinate and of W through the inverse transform.
        let [x, y, z] = world;
        let weighted_point = [x, y, z, self.weight];
        let mut local = [0.0; 3];
        for (row, out) in local.iter_mut().enumerate() {
            let mut sum = SkinSum::default();
            for (column, coordinate) in inverse.iter().zip(&weighted_point) {
                sum.add_scaled(coordinate, column[row]);
            }
            *out = sum.rounded("instance-local skin evaluation")?;
        }
        Ok((local, world_point))
    }

    pub(super) fn write_linear(&self, matrix: &mut EvaluationMatrix) -> Result<()> {
        for (out, column) in matrix[..3].iter_mut().zip(&self.columns) {
            for (out, sum) in out.iter_mut().zip(column) {
                *out = sum.rounded("frame linear map")?;
            }
        }
        Ok(())
    }
}

// A compensated sum of products. Track any loss from the correction itself and
// from product residuals below the F64 subnormal grid.
#[derive(Clone, Copy, Default)]
struct SkinSum {
    high: f64,
    low: f64,
    abs_error: f64,
}

impl SkinSum {
    fn add(&mut self, value: f64) {
        let (high, residual) = two_sum(self.high, value);
        self.high = high;
        self.add_low(residual);
    }

    fn add_low(&mut self, value: f64) {
        if value != 0.0 {
            let (low, discarded) = two_sum(self.low, value);
            self.low = low;
            if discarded != 0.0 {
                self.add_error(discarded.abs());
            }
        }
    }

    fn add_error(&mut self, bound: f64) {
        self.abs_error = (self.abs_error + bound).next_up();
    }

    fn add_product(&mut self, left: f64, right: f64) {
        const MIN_SUBNORMAL: f64 = f64::from_bits(1);
        // Above this magnitude even the least significant bit of the exact product fits.
        const EXACT_RESIDUAL_MIN: f64 = 2.0 * f64::MIN_POSITIVE / f64::EPSILON;
        let product = left * right;
        if product == 0.0 {
            if left != 0.0 && right != 0.0 {
                self.add_error(MIN_SUBNORMAL);
            }
            return;
        }
        self.add(product);
        let residual = if product.abs() <= EXACT_RESIDUAL_MIN {
            // Scale the smaller factor so the exact residual of a nonzero product fits.
            const SCALE: f64 = f64::from_bits((1023_u64 + 108) << 52);
            let (small, large) = if left.abs() < right.abs() {
                (left, right)
            } else {
                (right, left)
            };
            let scaled = (small * SCALE).mul_add(large, -product * SCALE);
            let residual = scaled / SCALE;
            if residual * SCALE != scaled {
                self.add_error(MIN_SUBNORMAL);
            }
            residual
        } else {
            left.mul_add(right, -product)
        };
        self.add_low(residual);
    }

    fn add_scaled(&mut self, sum: &Self, factor: f64) {
        if factor == 1.0 {
            self.add(sum.high);
            self.add_low(sum.low);
            if sum.abs_error != 0.0 {
                self.add_error(sum.abs_error);
            }
            return;
        }
        self.add_product(sum.high, factor);
        if sum.low != 0.0 {
            self.add_product(sum.low, factor);
        }
        if sum.abs_error != 0.0 && factor != 0.0 {
            self.add_error((sum.abs_error * factor.abs()).next_up());
        }
    }

    fn rounded(self, operation: &'static str) -> Result<f64> {
        const RELATIVE_ERROR_LIMIT: f64 = 64.0 * f64::EPSILON;
        let value = self.high + self.low;
        // Check discarded terms against the result, separately from its final F64 rounding.
        if !value.is_finite()
            || (self.abs_error != 0.0
                && (!self.abs_error.is_finite()
                    || self.abs_error > (RELATIVE_ERROR_LIMIT * value.abs()).next_down()))
        {
            return Err(EvaluationError::NumericFailure { operation });
        }
        Ok(value)
    }
}
