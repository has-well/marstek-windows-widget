//! How many requests the battery has answered.

use std::{collections::BTreeMap, time::Duration};

use crate::protocol::{CallOutcome, CallRecord};

/// Requests of one method since the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MethodStatistics {
    /// Useful replies.
    pub answered: u32,
    /// Requests without a reply.
    pub lost: u32,
    /// Replies with an error.
    pub refused: u32,
    total_time: Duration,
    /// Longest time of a useful reply.
    pub longest_time: Duration,
}

impl MethodStatistics {
    /// All requests.
    pub fn total(&self) -> u32 {
        self.answered + self.lost + self.refused
    }

    /// Average time of a useful reply in milliseconds.
    pub fn average_milliseconds(&self) -> u128 {
        self.total_time.as_millis() / u128::from(self.answered.max(1))
    }

    fn add(&mut self, record: &CallRecord) {
        match record.outcome {
            CallOutcome::Answered => {
                self.answered += 1;
                self.total_time += record.duration;
                self.longest_time = self.longest_time.max(record.duration);
            }
            CallOutcome::Lost => self.lost += 1,
            CallOutcome::Refused => self.refused += 1,
        }
    }
}

/// Requests of all methods since the start.
#[derive(Debug, Default)]
pub struct RequestStatistics {
    methods: BTreeMap<&'static str, MethodStatistics>,
}

impl RequestStatistics {
    /// Counts requests.
    pub fn record(&mut self, calls: &[CallRecord]) {
        for call in calls {
            self.methods.entry(call.method).or_default().add(call);
            if call.outcome != CallOutcome::Answered {
                log::info!(
                    "{}: {:?} after {} ms",
                    call.method,
                    call.outcome,
                    call.duration.as_millis()
                );
            }
        }
    }

    /// Statistics of all methods together.
    pub fn summary(&self) -> MethodStatistics {
        self.methods
            .values()
            .fold(MethodStatistics::default(), |sum, method| MethodStatistics {
                answered: sum.answered + method.answered,
                lost: sum.lost + method.lost,
                refused: sum.refused + method.refused,
                total_time: sum.total_time + method.total_time,
                longest_time: sum.longest_time.max(method.longest_time),
            })
    }

    /// Statistics of every method in alphabetical order.
    pub fn methods(&self) -> impl Iterator<Item = (&'static str, MethodStatistics)> {
        self.methods.iter().map(|(name, method)| (*name, *method))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_counted() {
        let mut requests = RequestStatistics::default();
        let call = |method, milliseconds, outcome| CallRecord {
            method,
            duration: Duration::from_millis(milliseconds),
            outcome,
        };
        requests.record(&[
            call("ES.GetStatus", 40, CallOutcome::Answered),
            call("ES.GetStatus", 3000, CallOutcome::Lost),
            call("ES.GetMode", 60, CallOutcome::Answered),
            call("Sys.GetInfo", 50, CallOutcome::Refused),
        ]);
        let summary = requests.summary();
        assert_eq!(
            (summary.total(), summary.answered, summary.average_milliseconds()),
            (4, 2, 50)
        );
    }
}
