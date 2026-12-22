//! Authenticated user wrapper with permission checking helpers.

use config::permission::Permission;

/// Represents an authenticated user with their permissions.
///
/// This is a lightweight view over the permissions already stored in the auth
/// state, so building it per request borrows instead of allocating.
#[derive(Debug, Clone, Copy)]
pub(super) struct Authenticated<'a> {
    permissions: &'a [Permission],
}

impl Authenticated<'_> {
    /// Creates a new authenticated user from a permission slice.
    #[cfg(test)]
    pub(super) const fn new(permissions: &[Permission]) -> Authenticated<'_> {
        Authenticated { permissions }
    }

    /// Checks if the user has a specific permission.
    ///
    /// Admin users automatically bypass permission checks.
    #[must_use = "callers must branch on whether the request is allowed"]
    pub(super) fn has_permission(&self, permission: Permission) -> bool {
        self.permissions
            .iter()
            .any(|granted| *granted == permission || *granted == Permission::Admin)
    }

    /// Checks if the user has the admin permission.
    #[cfg(test)]
    #[must_use = "callers must branch on whether the user bypasses checks"]
    pub(super) fn is_admin(&self) -> bool {
        self.permissions.contains(&Permission::Admin)
    }

    /// Returns the number of permission entries granted to this user.
    #[cfg(test)]
    #[must_use = "callers need the count to report the user's scope"]
    pub(super) const fn permission_count(&self) -> usize {
        self.permissions.len()
    }
}

/// Converts from `config::auth::User` to our `Authenticated`.
impl<'a> From<&'a config::auth::User> for Authenticated<'a> {
    fn from(user: &'a config::auth::User) -> Self {
        Self {
            permissions: &user.permissions,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_permission() {
        // ARRANGE
        let user = Authenticated::new(&[Permission::VmRead, Permission::VmCreate]);

        // ACT & ASSERT
        assert!(user.has_permission(Permission::VmRead));
        assert!(user.has_permission(Permission::VmCreate));

        assert!(!user.has_permission(Permission::VmDelete));
        assert!(!user.has_permission(Permission::Admin));
    }

    #[test]
    fn admin_has_all_permissions() {
        // ARRANGE
        let admin_user = Authenticated::new(&[Permission::Admin]);

        // ACT & ASSERT
        assert!(admin_user.has_permission(Permission::VmRead));
        assert!(admin_user.has_permission(Permission::VmCreate));
        assert!(admin_user.has_permission(Permission::VmDelete));
        assert!(admin_user.has_permission(Permission::AuthManage));
        assert!(admin_user.has_permission(Permission::SystemUpdate));

        assert!(admin_user.has_permission(Permission::Admin));
    }

    #[test]
    fn regular_user_limited_access() {
        // ARRANGE
        let regular_user = Authenticated::new(&[Permission::VmRead]);

        // ACT & ASSERT
        assert!(regular_user.has_permission(Permission::VmRead));

        assert!(!regular_user.has_permission(Permission::VmCreate));
        assert!(!regular_user.has_permission(Permission::VmDelete));
        assert!(!regular_user.has_permission(Permission::Admin));
    }

    #[test]
    fn is_admin() {
        // ARRANGE
        let regular = Authenticated::new(&[Permission::VmRead]);
        let admin = Authenticated::new(&[Permission::Admin]);

        // ACT & ASSERT
        assert!(!regular.is_admin());
        assert!(admin.is_admin());
    }

    #[test]
    fn permission_count() {
        // ARRANGE
        let user = Authenticated::new(&[Permission::VmRead, Permission::VmCreate]);

        // ACT
        let count = user.permission_count();

        // ASSERT
        assert_eq!(count, 2);
    }

    #[test]
    fn converts_from_config_user() {
        // ARRANGE
        let config_user = config::auth::User {
            fingerprint: "fp".to_owned(),
            permissions: vec![Permission::VmRead],
        };

        // ACT
        let user = Authenticated::from(&config_user);

        // ASSERT
        assert!(user.has_permission(Permission::VmRead));
        assert!(!user.has_permission(Permission::VmDelete));
        assert_eq!(user.permission_count(), config_user.permissions.len());
    }

    #[test]
    fn config_user_admin_bypasses_permission() {
        // ARRANGE
        let config_user = config::auth::User {
            fingerprint: "fp".to_owned(),
            permissions: vec![Permission::Admin],
        };

        // ACT
        let user = Authenticated::from(&config_user);

        // ASSERT
        assert!(user.has_permission(Permission::VmDelete));
        assert!(user.is_admin());
    }
}
