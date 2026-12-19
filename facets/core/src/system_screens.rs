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
    /// A developer of the current organization, or a super user.
    Developer,
    ManageOrg,
    /// Someone trusted with the whole server.
    SuperUser,
}

/// Keep in step with `allowed` in web/src/routes/(app)/(system)/+layout.svelte.
pub const SCREENS: &[(&str, Gate)] = &[
    ("/apps", Gate::Member),
    ("/assistant", Gate::Member),
    ("/profile", Gate::Member),
    ("/manuals", Gate::Member),
    ("/users", Gate::ManageUsers),
    ("/roles", Gate::ManageRoles),
    ("/schedules", Gate::Developer),
    ("/desk/settings", Gate::ManageOrg),
    ("/desk", Gate::SuperUser),
    ("/desk/mantle", Gate::Developer),
    ("/desk/plugin-activity", Gate::Developer),
    ("/desk/studio", Gate::Developer),
    ("/desk/studio/models", Gate::SuperUser),
    ("/desk/studio/demo", Gate::SuperUser),
    ("/organizations", Gate::SuperUser),
    ("/bridges", Gate::SuperUser),
    ("/settings", Gate::SuperUser),
    ("/studio", Gate::SuperUser),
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
            ("/schedules", Gate::Developer),
            ("/desk/settings", Gate::ManageOrg),
            ("/desk/settings/mail", Gate::ManageOrg),
            ("/desk", Gate::SuperUser),
            ("/desk/apps", Gate::SuperUser),
            ("/desk/mantle", Gate::Developer),
            ("/desk/plugin-activity", Gate::Developer),
            ("/desk/studio/api", Gate::Developer),
            ("/desk/studio/models/crm", Gate::SuperUser),
            ("/desk/studio/demo", Gate::SuperUser),
            ("/organizations/x", Gate::SuperUser),
            ("/bridges", Gate::SuperUser),
            ("/settings", Gate::SuperUser),
            ("/studio/a/b", Gate::SuperUser),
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
