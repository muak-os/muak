//! Muak role membership derived from the block device inventory.

use ::disk::role::Role;
use blockdev::model;

/// Returns true when `disk` carries the Muak STATE partition.
pub(crate) fn is_system(disk: &model::Disk) -> bool {
    has(disk, Role::State)
}

/// Returns true when a partition is mounted or carries a Muak role name.
pub(crate) fn in_use(partition: &model::Partition) -> bool {
    partition.mount_point().is_some()
        || matches!(
            partition.gpt_name().and_then(Role::from_gpt_name),
            Some(Role::State | Role::Ephemeral)
        )
}

fn has(disk: &model::Disk, role: Role) -> bool {
    disk.partitions()
        .iter()
        .any(|partition| partition.gpt_name().and_then(Role::from_gpt_name) == Some(role))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use blockdev::model::{Disk, Partition};

    use super::*;

    fn disk(partitions: Vec<Partition>) -> Disk {
        Disk::new(
            "sda".to_owned(),
            PathBuf::from("/dev/sda"),
            0,
            "sda".to_owned(),
        )
        .with_partitions(partitions)
    }

    fn partition(gpt_name: Option<&str>, mount_point: Option<&str>) -> Partition {
        Partition::new(1, 0, 0, "sda1".to_owned(), PathBuf::from("/dev/sda1"))
            .with_gpt_name(gpt_name.map(str::to_owned))
            .with_mount_point(mount_point.map(str::to_owned))
    }

    #[test]
    fn system_membership_follows_the_gpt_names() {
        // ARRANGE
        let system = disk(vec![partition(Some(Role::State.gpt_name()), None)]);
        let ephemeral = disk(vec![partition(Some(Role::Ephemeral.gpt_name()), None)]);

        // ACT
        let results = (is_system(&system), is_system(&ephemeral));

        // ASSERT
        assert_eq!(results, (true, false));
    }

    #[test]
    fn only_whole_gpt_names_count_as_muak_partitions() {
        // ARRANGE
        let renamed = disk(vec![
            partition(Some("STATE_OLD"), None),
            partition(Some("EPHEMERAL_OLD"), None),
        ]);

        // ACT
        let results = (
            is_system(&renamed),
            in_use(&renamed.partitions()[0]),
            in_use(&renamed.partitions()[1]),
        );

        // ASSERT
        assert_eq!(results, (false, false, false));
    }

    #[test]
    fn a_partition_is_in_use_when_mounted_or_named_for_a_muak_role() {
        // ARRANGE
        let mounted = partition(None, Some("/mnt"));
        let state = partition(Some(Role::State.gpt_name()), None);
        let ephemeral = partition(Some(Role::Ephemeral.gpt_name()), None);
        let esp = partition(Some(Role::Esp.gpt_name()), None);
        let bare = partition(None, None);

        // ACT
        let checked = [
            in_use(&mounted),
            in_use(&state),
            in_use(&ephemeral),
            in_use(&esp),
            in_use(&bare),
        ];

        // ASSERT
        assert_eq!(
            checked,
            [true, true, true, false, false],
            "mounted, STATE and EPHEMERAL are in use; the ESP is not"
        );
    }
}
