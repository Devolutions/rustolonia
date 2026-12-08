//! Calendar week numbers: .NET `Calendar.GetWeekOfYear` and the
//! calendar's `IsWeekNumberVisible` column.

use rustolonia_core::date::Date;

fn d(y: i32, m: u32, day: u32) -> Date {
    Date::new(y, m, day).unwrap()
}

#[test]
fn week_of_year_matches_dotnet() {
    rustolonia_theme_fluent::register();
    // FirstFourDayWeek, Monday.
    assert_eq!(d(2021, 1, 1).week_of_year(2, 1), 53);
    assert_eq!(d(2021, 1, 4).week_of_year(2, 1), 1);
    assert_eq!(d(2024, 12, 30).week_of_year(2, 1), 53, ".NET, not ISO");
    // FirstDay, Sunday.
    assert_eq!(d(2025, 1, 1).week_of_year(0, 0), 1);
    assert_eq!(d(2025, 1, 5).week_of_year(0, 0), 2);
    assert_eq!(d(2025, 12, 31).week_of_year(0, 0), 53);
    // FirstFullWeek, Sunday.
    assert_eq!(d(2022, 1, 1).week_of_year(1, 0), 52);
    assert_eq!(d(2022, 1, 2).week_of_year(1, 0), 1);
}
