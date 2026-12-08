//! The controller's commands: short hex frames ("SIP") carried inside the
//! local API's `tunnelSip` call (controller.rs).
//!
//! Each request is a command byte and its parameters; each reply starts with a
//! response byte that must be the one the command expects, or `00`, a refusal
//! (NAK) that echoes the command and gives a reason. Layouts follow pyrainbird's
//! `sipcommands.yaml`, which is the only description of them: Rain Bird
//! publishes none. Positions below are in hex characters, as there.

use std::fmt;

use crate::controller::ControllerError;

/// A command this API sends. Nothing else is ever sent to the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    ModelAndVersion,
    /// CurrentDateRequest: the controller's own date, local time.
    CurrentDate,
    /// CurrentTimeRequest: the controller's own time of day.
    CurrentTime,
    /// SetCurrentDateRequest: the controller's date, local time.
    SetDate {
        year: u16,
        month: u8,
        day: u8,
    },
    /// SetCurrentTimeRequest: the controller's time of day.
    SetTime {
        hour: u8,
        minute: u8,
        second: u8,
    },
    AvailableStations,
    ActiveStations,
    RainSensor,
    RainDelay,
    SetRainDelay {
        days: u16,
    },
    RunZone {
        zone: u16,
        minutes: u8,
    },
    StopIrrigation,
    /// RetrieveScheduleRequest: one page of the schedule (schedule.rs).
    SchedulePage {
        page: u8,
    },
    /// SetSchedulePageRequest: a page written back in the layout it reads in.
    /// pyrainbird's PR 673 checked this on an ESP-TM2 010A, firmware 2.10.
    SetSchedulePage {
        page: u8,
        body: Body,
    },
}

/// The bytes of a schedule page after its number: twelve at most on an
/// ESP-TM2, so a command stays `Copy`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Body {
    bytes: [u8; Body::MAX],
    len: usize,
}

impl Body {
    const MAX: usize = 16;

    pub(crate) fn new(bytes: &[u8]) -> Self {
        assert!(bytes.len() <= Self::MAX, "a schedule page holds 16 bytes");
        let mut out = [0; Self::MAX];
        out[..bytes.len()].copy_from_slice(bytes);
        Self {
            bytes: out,
            len: bytes.len(),
        }
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(self.bytes()))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

impl Command {
    /// The frame as hex, its length in bytes, and the response byte it expects.
    pub(crate) fn frame(self) -> (String, usize, &'static str) {
        match self {
            Command::ModelAndVersion => ("02".into(), 1, "82"),
            Command::CurrentDate => ("12".into(), 1, "92"),
            Command::CurrentTime => ("10".into(), 1, "90"),
            // As the replies lay them out: day (2, 2), month (4, 1), year (5, 3).
            Command::SetDate { year, month, day } => {
                (format!("13{day:02X}{month:01X}{year:03X}"), 4, "01")
            }
            Command::SetTime {
                hour,
                minute,
                second,
            } => (format!("11{hour:02X}{minute:02X}{second:02X}"), 4, "01"),
            // Page 0: zones 1 to 32, every zone a residential controller has.
            Command::AvailableStations => ("0300".into(), 2, "83"),
            Command::ActiveStations => ("3F00".into(), 2, "BF"),
            Command::RainSensor => ("3E".into(), 1, "BE"),
            Command::RainDelay => ("36".into(), 1, "B6"),
            Command::SetRainDelay { days } => (format!("37{days:04X}"), 3, "01"),
            Command::RunZone { zone, minutes } => (format!("39{zone:04X}{minutes:02X}"), 4, "01"),
            Command::StopIrrigation => ("40".into(), 1, "01"),
            Command::SchedulePage { page } => (format!("2000{page:02X}"), 3, "A0"),
            Command::SetSchedulePage { page, body } => (
                format!("2100{page:02X}{}", hex(body.bytes())),
                3 + body.bytes().len(),
                "01",
            ),
        }
    }
}

/// A reply checked against the command that asked for it.
pub(crate) fn check(command: Command, reply: &str) -> Result<String, ControllerError> {
    let (_, _, expected) = command.frame();
    let reply = reply.to_ascii_uppercase();
    let code = reply.get(..2).ok_or_else(|| short(command, &reply))?;
    if code == "00" {
        // NotAcknowledgeResponse: commandEcho (2, 2), NAKCode (4, 2).
        let reason = reply.get(4..6).unwrap_or("??").to_string();
        return Err(ControllerError::Refused {
            command: format!("{command:?}"),
            reason,
        });
    }
    if code != expected {
        return Err(ControllerError::Protocol(format!(
            "{command:?} expected a {expected} reply, got {reply}"
        )));
    }
    Ok(reply)
}

fn short(command: Command, reply: &str) -> ControllerError {
    ControllerError::Protocol(format!("{command:?}: reply too short ({reply:?})"))
}

fn field(reply: &str, at: usize, len: usize) -> Result<u32, ControllerError> {
    let hex = reply
        .get(at..at + len)
        .ok_or_else(|| ControllerError::Protocol(format!("reply {reply} has no field at {at}")))?;
    u32::from_str_radix(hex, 16)
        .map_err(|_| ControllerError::Protocol(format!("reply {reply}: {hex} is not hex")))
}

/// ModelAndVersionResponse: modelID (2, 4), protocol major (6, 2), minor (8, 2).
pub(crate) fn model_and_version(reply: &str) -> Result<(String, String), ControllerError> {
    let id = reply
        .get(2..6)
        .ok_or_else(|| ControllerError::Protocol(format!("model reply {reply} is too short")))?
        .to_string();
    let version = format!("{}.{}", field(reply, 6, 2)?, field(reply, 8, 2)?);
    Ok((id, version))
}

/// AvailableStationsResponse (setStations) and CurrentStationsActiveResponse
/// (activeStations) share a layout: page (2, 2), then a 32-zone mask (4, 8).
/// Each byte covers eight zones, lowest bit first: `FF0F0000` is zones 1-12.
pub(crate) fn zones(reply: &str) -> Result<Vec<u16>, ControllerError> {
    let mut found = Vec::new();
    for byte in 0..4 {
        let bits = field(reply, 4 + byte * 2, 2)?;
        for bit in 0..8 {
            if bits & (1 << bit) != 0 {
                found.push((byte * 8 + bit + 1) as u16);
            }
        }
    }
    Ok(found)
}

/// CurrentRainSensorStateResponse: sensorState (2, 2). Set while the sensor
/// reports rain, which holds back the schedule unless the sensor is bypassed.
pub(crate) fn rain_sensor(reply: &str) -> Result<bool, ControllerError> {
    Ok(field(reply, 2, 2)? != 0)
}

/// CurrentDateResponse: day (2, 2), month (4, 1), year (5, 3), as year,
/// month, day.
pub(crate) fn date(reply: &str) -> Result<(u16, u8, u8), ControllerError> {
    let day = field(reply, 2, 2)? as u8;
    let month = field(reply, 4, 1)? as u8;
    let year = field(reply, 5, 3)? as u16;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err(ControllerError::Protocol(format!("{reply} is not a date")));
    }
    Ok((year, month, day))
}

/// CurrentTimeResponse: hour (2, 2), minute (4, 2), second (6, 2).
pub(crate) fn time(reply: &str) -> Result<(u8, u8, u8), ControllerError> {
    let hour = field(reply, 2, 2)? as u8;
    let minute = field(reply, 4, 2)? as u8;
    let second = field(reply, 6, 2)? as u8;
    if hour > 23 || minute > 59 || second > 59 {
        return Err(ControllerError::Protocol(format!("{reply} is not a time")));
    }
    Ok((hour, minute, second))
}

/// RainDelaySettingResponse: delaySetting (2, 4), in days.
pub(crate) fn rain_delay(reply: &str) -> Result<u16, ControllerError> {
    Ok(field(reply, 2, 4)? as u16)
}

/// RetrieveScheduleResponse: the page number (2, 4), then the page's bytes.
/// The number is checked, so a reply never lands in the wrong program.
pub(crate) fn schedule_page(reply: &str, page: u8) -> Result<Vec<u8>, ControllerError> {
    let got = field(reply, 2, 4)?;
    if got != u32::from(page) {
        return Err(ControllerError::Protocol(format!(
            "asked for schedule page {page:02X}, got {got:02X} ({reply})"
        )));
    }
    let data = reply.get(6..).unwrap_or("");
    if data.len() % 2 != 0 {
        return Err(ControllerError::Protocol(format!(
            "schedule page {reply} has half a byte"
        )));
    }
    (0..data.len())
        .step_by(2)
        .map(|at| field(data, at, 2).map(|b| b as u8))
        .collect()
}

/// The model names pyrainbird's `models.yaml` gives each model ID.
pub(crate) fn model_name(id: &str) -> &'static str {
    match id.to_ascii_uppercase().as_str() {
        "0003" => "ESP-RZXe",
        "0005" | "000A" | "010A" => "ESP-TM2",
        "0006" => "ST8x-WiFi",
        "0007" | "0107" => "ESP-Me",
        "0008" => "ST8x-WiFi2",
        "0009" => "ESP-ME3",
        "000B" => "BAT-BT",
        "000C" => "LXME2",
        "000D" => "LX-IVM",
        "000E" => "LX-IVM Pro",
        "0011" => "ESP-2WIRE",
        "0014" => "TM2R",
        "0015" => "TRU",
        "0016" | "0017" => "BAT-PRO",
        "0018" | "0019" => "BAT-PRO Flow",
        "0099" | "0100" => "TBOS-BT",
        "0103" => "ESP-RZXe2",
        "0812" => "RC2",
        "0813" => "ARC8",
        _ => "Rain Bird controller",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_match_pyrainbird() {
        assert_eq!(Command::ModelAndVersion.frame(), ("02".into(), 1, "82"));
        assert_eq!(Command::AvailableStations.frame(), ("0300".into(), 2, "83"));
        assert_eq!(Command::ActiveStations.frame(), ("3F00".into(), 2, "BF"));
        assert_eq!(
            Command::SetRainDelay { days: 3 }.frame(),
            ("370003".into(), 3, "01")
        );
        assert_eq!(
            Command::RunZone {
                zone: 12,
                minutes: 15
            }
            .frame(),
            ("39000C0F".into(), 4, "01")
        );
        assert_eq!(Command::StopIrrigation.frame(), ("40".into(), 1, "01"));
        assert_eq!(
            Command::SchedulePage { page: 0x61 }.frame(),
            ("200061".into(), 3, "A0")
        );
        // pyrainbird: encode("SetSchedulePageRequest", "0060f0ffff").
        assert_eq!(
            Command::SetSchedulePage {
                page: 0x60,
                body: Body::new(&[0xF0, 0xFF, 0xFF])
            }
            .frame(),
            ("210060F0FFFF".into(), 6, "01")
        );
    }

    #[test]
    fn schedule_pages_decode_and_check_their_number() {
        // Read from this controller: program A on Fridays, then its starts.
        assert_eq!(
            schedule_page("A00010200201006400", 0x10).unwrap(),
            vec![0x20, 0x02, 0x01, 0x00, 0x64, 0x00]
        );
        assert_eq!(
            schedule_page("A0006001E00168FFFFFFFF", 0x60).unwrap(),
            vec![0x01, 0xE0, 0x01, 0x68, 0xFF, 0xFF, 0xFF, 0xFF]
        );
        assert!(matches!(
            schedule_page("A00011200201006400", 0x10),
            Err(ControllerError::Protocol(_))
        ));
        assert!(check(Command::SchedulePage { page: 0x10 }, "A00010200201006400").is_ok());
        assert!(
            check(
                Command::SetSchedulePage {
                    page: 0x10,
                    body: Body::new(&[0x20])
                },
                "0121"
            )
            .is_ok()
        );
    }

    #[test]
    fn the_date_reads_as_the_controller_keeps_it() {
        assert_eq!(Command::CurrentDate.frame(), ("12".into(), 1, "92"));
        // 5 December 2026.
        assert_eq!(date("9205C7EA").unwrap(), (2026, 12, 5));
        assert!(date("9200C7EA").is_err());
        assert_eq!(Command::CurrentTime.frame(), ("10".into(), 1, "90"));
        // 19:05:30.
        assert_eq!(time("9013051E").unwrap(), (19, 5, 30));
        assert!(time("9018051E").is_err());
        // Setting them writes the same layout back, and the controller acknowledges.
        let set = Command::SetDate {
            year: 2026,
            month: 12,
            day: 5,
        };
        assert_eq!(set.frame(), ("1305C7EA".into(), 4, "01"));
        assert_eq!(
            date(&format!("92{}", &set.frame().0[2..])).unwrap(),
            (2026, 12, 5)
        );
        let set = Command::SetTime {
            hour: 19,
            minute: 5,
            second: 30,
        };
        assert_eq!(set.frame(), ("1113051E".into(), 4, "01"));
        assert!(check(set, "0111").is_ok());
    }

    #[test]
    fn zone_mask_is_lowest_bit_first() {
        // This controller: twelve zones.
        assert_eq!(
            zones("8300FF0F0000").unwrap(),
            (1..=12).collect::<Vec<u16>>()
        );
        assert_eq!(zones("BF0004000000").unwrap(), vec![3]);
        assert_eq!(zones("BF0000000000").unwrap(), Vec::<u16>::new());
    }

    #[test]
    fn model_reply_decodes() {
        let (id, version) = model_and_version("82010A020A").unwrap();
        assert_eq!(id, "010A");
        assert_eq!(model_name(&id), "ESP-TM2");
        assert_eq!(version, "2.10");
    }

    #[test]
    fn a_nak_is_a_refusal() {
        let err = check(
            Command::RunZone {
                zone: 40,
                minutes: 5,
            },
            "003902",
        )
        .unwrap_err();
        assert!(matches!(err, ControllerError::Refused { reason, .. } if reason == "02"));
    }

    #[test]
    fn the_wrong_reply_is_a_protocol_error() {
        assert!(matches!(
            check(Command::RainDelay, "BE01"),
            Err(ControllerError::Protocol(_))
        ));
        assert_eq!(check(Command::RainDelay, "b60002").unwrap(), "B60002");
        assert_eq!(rain_delay("B60002").unwrap(), 2);
        assert!(rain_sensor("BE01").unwrap());
    }
}
