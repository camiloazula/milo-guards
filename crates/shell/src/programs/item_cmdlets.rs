//! Which arguments of a PowerShell cmdlet name its items.
//!
//! They are the values of the parameters that take a list of paths, and the
//! arguments by position.

use crate::arg::Arg;
use crate::powershell::Params;
use crate::unit::Unit;

/// Returns each value of the parameters `names`, with the rest of its comma list.
///
/// See [`Params::values`]. An example list is `-Path a,b`.
pub(crate) fn named_lists<'a>(unit: &'a Unit, params: &Params<'a>, names: &[&str]) -> Vec<&'a Arg> {
    params
        .values(names)
        .into_iter()
        .flat_map(|value| unit.list(value).unwrap_or_else(|| vec![value]))
        .collect()
}

/// Returns the arguments no parameter takes, each with the rest of its list.
///
/// The items of a list that a parameter's value starts are that parameter's.
/// Every positional is taken when the unit does not know its lists.
pub(crate) fn free<'a>(unit: &'a Unit, params: &Params<'a>) -> Vec<&'a Arg> {
    positionals(unit, params).into_iter().flatten().collect()
}

/// Returns the arguments no parameter takes, by position.
///
/// Each is a list, with the rest of it (see [`free`]). When the unit does not
/// know its lists, each is alone.
pub(crate) fn positionals<'a>(unit: &'a Unit, params: &Params<'a>) -> Vec<Vec<&'a Arg>> {
    params
        .positional
        .iter()
        .copied()
        .filter_map(|arg| match unit.continues(arg) {
            // On a list another argument starts, with that one.
            Some(true) => None,
            Some(false) => Some(unit.list(arg).unwrap_or_else(|| vec![arg])),
            None => Some(vec![arg]),
        })
        .collect()
}
