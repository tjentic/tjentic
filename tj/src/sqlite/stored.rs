use std::{fmt, str::Utf8Error};

use chrono::{DateTime, Utc};
use diesel::{
    deserialize::{self, FromSql, Queryable},
    sql_types::{BigInt, Bool, Nullable, SingleValue, Text},
    sqlite::{Sqlite, SqliteType, SqliteValue},
};
use thiserror::Error;

use super::ReadError;

/// A column's value as the database stored it, checked against the storage class its Rust type
/// needs only when a conversion reads it.
///
/// Diesel reads a value of any storage class the way `SQLite`'s `sqlite3_value_*` functions convert
/// it: an integer reads as its decimal text and text as a number, or zero. Python and older
/// listener builds also wrote these rows, so a value of another class is invalid stored data, as
/// the listener read it before it moved to Diesel. Holding the mismatch here lets the rest of the
/// row be read, so a scan quarantines only the record that holds it.
pub(super) struct Stored<T>(Result<T, Mismatch>);

impl<T> Stored<T> {
    /// The value, or invalid data in `column`.
    pub(super) fn read(self, column: &'static str) -> Result<T, ReadError> {
        self.0.map_err(|mismatch| mismatch.at(column))
    }

    /// A reference to the value, or invalid data in `column`.
    pub(super) fn checked(&self, column: &'static str) -> Result<&T, ReadError> {
        self.0.as_ref().map_err(|mismatch| mismatch.at(column))
    }

    /// Whether the column holds exactly `value`.
    pub(super) fn holds(&self, value: &T) -> bool
    where
        T: PartialEq,
    {
        self.0.as_ref().is_ok_and(|stored| stored == value)
    }
}

impl<T> Stored<Option<T>> {
    /// A value this row needs from a column that can be NULL, such as one from an outer join.
    pub(super) fn required(self, column: &'static str) -> Result<T, ReadError> {
        self.0
            .and_then(|value| value.ok_or(Mismatch::NULL))
            .map_err(|mismatch| mismatch.at(column))
    }

    /// A reference to a value this row needs from a column that can be NULL.
    pub(super) fn present(&self, column: &'static str) -> Result<&T, ReadError> {
        match &self.0 {
            Ok(Some(value)) => Ok(value),
            Ok(None) => Err(Mismatch::NULL.at(column)),
            Err(mismatch) => Err(mismatch.at(column)),
        }
    }

    /// Whether the column holds NULL, as an outer join's columns do when it finds no row.
    pub(super) fn is_null(&self) -> bool {
        matches!(self.0, Ok(None))
    }
}

impl Stored<String> {
    /// A timestamp stored as RFC 3339 text.
    pub(super) fn time(&self, column: &'static str) -> Result<DateTime<Utc>, ReadError> {
        DateTime::parse_from_rfc3339(self.checked(column)?)
            .map(|time| time.with_timezone(&Utc))
            .map_err(|e| ReadError::invalid(column, e))
    }
}

impl Stored<Option<String>> {
    /// A timestamp stored as RFC 3339 text, or NULL.
    pub(super) fn optional_time(
        &self,
        column: &'static str,
    ) -> Result<Option<DateTime<Utc>>, ReadError> {
        self.checked(column)?
            .as_deref()
            .map(|text| {
                DateTime::parse_from_rfc3339(text)
                    .map(|time| time.with_timezone(&Utc))
                    .map_err(|e| ReadError::invalid(column, e))
            })
            .transpose()
    }
}

impl<ST, T: Class<ST>> FromSql<ST, Sqlite> for Stored<T> {
    fn from_sql(value: SqliteValue<'_, '_, '_>) -> deserialize::Result<Self> {
        Ok(Self(T::read(Some(value))))
    }

    fn from_nullable_sql(value: Option<SqliteValue<'_, '_, '_>>) -> deserialize::Result<Self> {
        Ok(Self(T::read(value)))
    }
}

/// A column read on its own, as Diesel's own value types are.
impl<ST, T> Queryable<ST, Sqlite> for Stored<T>
where
    ST: SingleValue,
    T: Class<ST>,
{
    type Row = Self;

    fn build(row: Self) -> deserialize::Result<Self> {
        Ok(row)
    }
}

/// How a Rust type reads a stored value of the SQL type `ST`, where `None` is NULL.
pub(super) trait Class<ST>: Sized {
    /// The value, or what the column held instead.
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch>;
}

impl Class<Text> for String {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        let value = Mismatch::check(value, SqliteType::Text, "text")?;
        // Diesel's `String` checks that the text is UTF-8.
        <String as FromSql<Text, Sqlite>>::from_sql(value).map_err(|error| Mismatch {
            expected: "text",
            found: match error.downcast::<Utf8Error>() {
                Ok(utf8) => Found::Utf8(*utf8),
                Err(_) => Found::Text,
            },
        })
    }
}

impl Class<BigInt> for i64 {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        Ok(Mismatch::check(value, SqliteType::Long, "an integer")?.read_long())
    }
}

impl Class<Bool> for bool {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        // A boolean is stored as an integer, and any integer other than zero is true.
        Ok(Mismatch::check(value, SqliteType::Long, "an integer")?.read_long() != 0)
    }
}

/// A column declared nullable, as every view column is, still needs a value for a required field.
impl Class<Nullable<Text>> for String {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        <Self as Class<Text>>::read(value)
    }
}

/// A nullable column read for a required integer.
impl Class<Nullable<BigInt>> for i64 {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        <Self as Class<BigInt>>::read(value)
    }
}

/// A nullable column read for a required boolean.
impl Class<Nullable<Bool>> for bool {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        <Self as Class<Bool>>::read(value)
    }
}

impl<ST, T: Class<ST>> Class<Nullable<ST>> for Option<T> {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        value.map(|value| T::read(Some(value))).transpose()
    }
}

/// A `NOT NULL` text column read where NULL is allowed, as a launch's wrapper start time is, through
/// the reader it shares with a session's nullable one. A missing value is still refused there.
impl<T: Class<Text>> Class<Text> for Option<T> {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        value.map(|value| T::read(Some(value))).transpose()
    }
}

/// A `NOT NULL` integer column read where NULL is allowed.
impl<T: Class<BigInt>> Class<BigInt> for Option<T> {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        value.map(|value| T::read(Some(value))).transpose()
    }
}

/// A `NOT NULL` boolean column read where NULL is allowed.
impl<T: Class<Bool>> Class<Bool> for Option<T> {
    fn read(value: Option<SqliteValue<'_, '_, '_>>) -> Result<Self, Mismatch> {
        value.map(|value| T::read(Some(value))).transpose()
    }
}

/// A stored value of another storage class than its column's Rust type reads.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mismatch {
    expected: &'static str,
    found: Found,
}

impl Mismatch {
    /// A NULL where a value is required.
    const NULL: Self = Self {
        expected: "a value",
        found: Found::Null,
    };

    /// The value when it has the storage class `class`.
    fn check<'r, 's, 'q>(
        value: Option<SqliteValue<'r, 's, 'q>>,
        class: SqliteType,
        expected: &'static str,
    ) -> Result<SqliteValue<'r, 's, 'q>, Self> {
        let found = match value.as_ref().and_then(SqliteValue::value_type) {
            Some(stored) if stored == class => return value.ok_or(Self::NULL),
            Some(SqliteType::Text) => Found::Text,
            Some(SqliteType::Binary) => Found::Blob,
            Some(SqliteType::Double | SqliteType::Float) => Found::Real,
            Some(_) => Found::Integer,
            None => Found::Null,
        };
        Err(Self { expected, found })
    }

    /// This mismatch, as invalid data in a named column.
    fn at(self, column: &'static str) -> ReadError {
        ReadError::invalid(
            "workflow column",
            ColumnError {
                column,
                mismatch: self,
            },
        )
    }
}

/// The storage class a column held.
#[derive(Debug, Clone, Copy)]
enum Found {
    Null,
    Integer,
    Real,
    Text,
    Blob,
    Utf8(Utf8Error),
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("NULL"),
            Self::Integer => f.write_str("an integer"),
            Self::Real => f.write_str("a real number"),
            Self::Text => f.write_str("text"),
            Self::Blob => f.write_str("a blob"),
            Self::Utf8(error) => write!(f, "text that is not UTF-8 ({error})"),
        }
    }
}

/// A named column holds a value of the wrong storage class.
#[derive(Debug, Error)]
#[error("{column} holds {}, not {}", .mismatch.found, .mismatch.expected)]
struct ColumnError {
    column: &'static str,
    mismatch: Mismatch,
}
