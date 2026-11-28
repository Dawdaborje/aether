//! The kernel's own screens (`/users`, `/desk/settings`, ...) and who may open them, on the server.
//!
//! The web app decides this in the browser too; manuals need the same answer here, so a manual tied to a kernel
//! screen is only sent to someone who may open that screen.

/// What a kernel screen needs from the caller (see `PageAccess::may_open_screen` in `pages_api`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// Any signed-in member.
    Member,
    ManageUsers,
    ManageRoles,
    /// A developer of the current organization.
    OrgDeveloper,
    ManageOrg,
    /// An unrestricted developer.
    Developer,
}

/// Keep in step with `allowed` in web/src/routes/(app)/(system)/+layout.svelte.
pub const SCREENS: &[(&str, Gate)] = &[
    ("/apps", Gate::Member),
    ("/assistant", Gate::Member),
    ("/profile", Gate::Member),
    ("/manuals", Gate::Member),
    ("/users", Gate::ManageUsers),
    ("/roles", Gate::ManageRoles),
    ("/schedules", Gate::OrgDeveloper),
    ("/desk/settings", Gate::ManageOrg),
    ("/desk", Gate::Developer),
    ("/organizations", Gate::Developer),
    ("/bridges", Gate::Developer),
    ("/settings", Gate::Developer),
    ("/studio", Gate::Developer),
];

/// The gate of the kernel screen at `path`: the longest matching prefix, on segment boundaries.
pub fn screen_for(path: &str) -> Option<Gate> {
    SCREENS
        .iter()
        .filter(|(prefix, _)| path.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
        .max_by_key(|(prefix, _)| prefix.len())
        .map(|(_, gate)| *gate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_has_its_gate() {
        for (path, gate) in [
            ("/apps", Gate::Member),
            ("/apps/crm", Gate::Member),
            ("/assistant", Gate::Member),
            ("/profile/security", Gate::Member),
            ("/manuals", Gate::Member),
            ("/manuals/crm/contacts", Gate::Member),
            ("/users", Gate::ManageUsers),
            ("/users/", Gate::ManageUsers),
            ("/roles/admin", Gate::ManageRoles),
            ("/schedules", Gate::OrgDeveloper),
            ("/desk/settings", Gate::ManageOrg),
            ("/desk/settings/mail", Gate::ManageOrg),
            ("/desk", Gate::Developer),
            ("/desk/apps", Gate::Developer),
            ("/organizations/x", Gate::Developer),
            ("/bridges", Gate::Developer),
            ("/settings", Gate::Developer),
            ("/studio/a/b", Gate::Developer),
        ] {
            assert_eq!(screen_for(path), Some(gate), "{path}");
        }
    }

    #[test]
    fn other_paths_are_not_kernel_screens() {
        for path in ["/", "/crm", "/usersx", "/desksettings", "/desk-settings", "/apps2", "", "users"] {
            assert_eq!(screen_for(path), None, "{path}");
        }
    }
}
