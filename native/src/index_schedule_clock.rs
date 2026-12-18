//! Calendar calculations for timers anchored to an hour in Windows local time.
use crate::util::{Res, err};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};
use windows::Win32::{
    Foundation::SYSTEMTIME,
    System::Time::{
        DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation, GetTimeZoneInformationForYear,
        SystemTimeToTzSpecificLocalTimeEx, TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION,
    },
};

pub(crate) fn local_date_time(stamp: i64) -> Res<PrimitiveDateTime> {
    WindowsClock::current()?.local_date_time(stamp)
}

pub(crate) fn next_daily(now: i64, hour: u8) -> Res<i64> {
    WindowsClock::current()?.next_daily(now, hour)
}

struct WindowsClock {
    zone: DYNAMIC_TIME_ZONE_INFORMATION,
}

impl WindowsClock {
    fn current() -> Res<Self> {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        if unsafe { GetDynamicTimeZoneInformation(&mut zone) } == TIME_ZONE_ID_INVALID {
            return Err("Cannot read the current Windows time zone.".into());
        }
        Ok(Self { zone })
    }

    fn local_date_time(&self, stamp: i64) -> Res<PrimitiveDateTime> {
        let utc = OffsetDateTime::from_unix_timestamp(stamp).map_err(err)?;
        let universal = SYSTEMTIME {
            wYear: windows_year(utc.year())?,
            wMonth: u8::from(utc.month()).into(),
            wDay: utc.day().into(),
            wHour: utc.hour().into(),
            wMinute: utc.minute().into(),
            wSecond: utc.second().into(),
            ..Default::default()
        };
        let mut local = SYSTEMTIME::default();
        unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&self.zone), &universal, &mut local) }
            .map_err(|error| format!("Cannot convert the indexing timer to Windows local time. {error}"))?;
        let month = Month::try_from(local.wMonth as u8).map_err(err)?;
        let date = Date::from_calendar_date(local.wYear.into(), month, local.wDay as u8).map_err(err)?;
        date.with_hms(local.wHour as u8, local.wMinute as u8, local.wSecond as u8).map_err(err)
    }

    fn biases(&self, date: Date) -> Res<[i64; 2]> {
        let year = windows_year(date.year())?;
        let mut rule = TIME_ZONE_INFORMATION::default();
        let dynamic = !self.zone.DynamicDaylightTimeDisabled && self.zone.TimeZoneKeyName[0] != 0;
        if dynamic {
            // Windows expects the local year, which can differ from the UTC year near midnight.
            unsafe { GetTimeZoneInformationForYear(year, Some(&self.zone), &mut rule) }
                .map_err(|error| format!("Cannot read the Windows time-zone rules for {year}. {error}"))?;
            return Ok([
                i64::from(rule.Bias) + i64::from(rule.StandardBias),
                i64::from(rule.Bias) + i64::from(rule.DaylightBias),
            ]);
        }
        Ok([
            i64::from(self.zone.Bias) + i64::from(self.zone.StandardBias),
            i64::from(self.zone.Bias) + i64::from(self.zone.DaylightBias),
        ])
    }

    fn earliest_on(&self, date: Date, hour: u8) -> Res<Option<i64>> {
        let [standard, daylight] = self.biases(date)?;
        let biases = [standard.min(daylight), standard.max(daylight)];
        for wall_minute in u16::from(hour) * 60..24 * 60 {
            let wall = date.with_time(Time::from_hms((wall_minute / 60) as u8, (wall_minute % 60) as u8, 0).map_err(err)?);
            let wall_stamp = wall.assume_utc().unix_timestamp();
            for bias in biases {
                let candidate = wall_stamp + bias * 60;
                // Reject nonexistent minutes by checking the conversion back to wall time.
                // Ascending UTC candidates choose the first occurrence of a repeated minute.
                if self.local_date_time(candidate)? == wall {
                    return Ok(Some(candidate));
                }
            }
        }
        // A civil date removed by a time-zone change has no occurrence of its own.
        Ok(None)
    }

    fn next_daily(&self, now: i64, hour: u8) -> Res<i64> {
        if hour >= 24 {
            return Err("Choose an hour from 0 to 23.".into());
        }
        let mut date = self.local_date_time(now)?.date();
        // Check today and the following dates, including a potential skipped civil date.
        for _ in 0..3 {
            if let Some(candidate) = self.earliest_on(date, hour)? && candidate > now {
                return Ok(candidate);
            }
            date = date.next_day().ok_or("The next indexing date is out of range.")?;
        }
        Err("Cannot find the next daily indexing time in the Windows time zone.".into())
    }
}

fn windows_year(year: i32) -> Res<u16> {
    if !(1601..=9999).contains(&year) {
        return Err("The indexing date is out of range.".into());
    }
    Ok(year as u16)
}
