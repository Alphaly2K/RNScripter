// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Exec, NumberParser, Vm};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum NumberTarget {
    Scalar(u16),
    Array { slot: u16, index: u64 },
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct NumericArray {
    lengths: Vec<u32>,
    values: BTreeMap<u64, i32>,
}

impl NumericArray {
    pub(super) const MAX_DIMENSIONS: usize = 20;

    fn size(&self) -> Option<u64> {
        if self.lengths.is_empty() || self.lengths.len() > Self::MAX_DIMENSIONS {
            return None;
        }
        self.lengths.iter().try_fold(1_u64, |size, &length| {
            size.checked_mul(u64::from(length))
                .filter(|&total| total != 0)
        })
    }

    pub(super) fn valid(&self) -> bool {
        self.size()
            .is_some_and(|size| self.values.keys().all(|&index| index < size))
    }

    pub(super) fn contains_offset(&self, offset: u64) -> bool {
        self.size().is_some_and(|size| offset < size)
    }

    fn offset(&self, indices: &[i32]) -> Exec<u64> {
        if indices.len() != self.lengths.len() {
            return Err("wrong number of array indices".into());
        }
        let mut offset = 0;
        for (&index, &length) in indices.iter().zip(&self.lengths) {
            let index = u32::try_from(index)
                .ok()
                .filter(|&index| index < length)
                .ok_or("array index out of range")?;
            offset = offset * u64::from(length) + u64::from(index);
        }
        Ok(offset)
    }
}

impl Vm<'_> {
    pub(super) fn declare_array(&mut self, expression: &str) -> Exec {
        let (slot, indices, end) = NumberParser::parse_array(self, expression)?;
        if !expression[end..].trim().is_empty() {
            return Err("unexpected text after array dimensions".into());
        }
        let lengths = indices
            .into_iter()
            .map(|bound| {
                u32::try_from(bound)
                    .map(|bound| bound + 1)
                    .map_err(|_| "negative array dimension")
            })
            .collect::<Result<_, _>>()?;
        let array = NumericArray {
            lengths,
            values: BTreeMap::new(),
        };
        if array.size().is_none() {
            return Err("array dimensions overflow".into());
        }
        if let Some(previous) = self.arrays.get(&slot) {
            if array.lengths != previous.lengths {
                return Err(format!(
                    "array ?{slot} is already declared with different dimensions"
                ));
            }
        } else {
            self.arrays.insert(slot, array);
        }
        Ok(())
    }

    pub(super) fn array_target(&self, slot: u16, indices: &[i32]) -> Exec<NumberTarget> {
        let array = self
            .arrays
            .get(&slot)
            .ok_or_else(|| format!("array ?{slot} is not declared"))?;
        Ok(NumberTarget::Array {
            slot,
            index: array.offset(indices)?,
        })
    }

    pub(super) fn number_target(&self, expression: &str) -> Exec<NumberTarget> {
        if expression.trim_start().starts_with('?') {
            let (slot, indices, end) = NumberParser::parse_array(self, expression)?;
            if !expression[end..].trim().is_empty() {
                return Err("unexpected text after array indices".into());
            }
            self.array_target(slot, &indices)
        } else {
            Ok(NumberTarget::Scalar(self.slot(expression, '%')?))
        }
    }

    pub(super) fn target_offset(&self, target: NumberTarget, offset: usize) -> Exec<NumberTarget> {
        match target {
            NumberTarget::Scalar(slot) => u16::try_from(offset)
                .ok()
                .and_then(|offset| slot.checked_add(offset))
                .map(NumberTarget::Scalar)
                .ok_or_else(|| "variable slot out of range".into()),
            NumberTarget::Array { slot, index } => {
                let last = u64::from(*self.arrays[&slot].lengths.last().expect("declared array"));
                let offset = offset as u64;
                if offset >= last - index % last {
                    return Err("assignment exceeds the last array dimension".into());
                }
                Ok(NumberTarget::Array {
                    slot,
                    index: index + offset,
                })
            }
        }
    }

    pub(super) fn read_number(&self, target: NumberTarget) -> i32 {
        match target {
            NumberTarget::Scalar(slot) => self.number(slot),
            NumberTarget::Array { slot, index } => self.arrays[&slot]
                .values
                .get(&index)
                .copied()
                .unwrap_or_default(),
        }
    }

    pub(super) fn write_number(&mut self, target: NumberTarget, value: i32) {
        match target {
            NumberTarget::Scalar(slot) => {
                let value = self
                    .numeric_limits
                    .get(&slot)
                    .map_or(value, |&[min, max]| value.clamp(min, max));
                self.numbers.insert(slot, value);
            }
            NumberTarget::Array { slot, index } => {
                let array = self.arrays.get_mut(&slot).expect("declared array");
                if value == 0 {
                    array.values.remove(&index);
                } else {
                    array.values.insert(index, value);
                }
            }
        }
    }
}
