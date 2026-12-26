//! Conversion of the install plan into its API representation.

use ::disk::plan::Size;
use api::provision::install::{Plan as ApiPlan, PlannedPartition as ApiPartition};

use super::inventory::to_disk_info;
use crate::install::plan::{Plan as DomainPlan, PlannedPartition as DomainPartition};

/// Converts an install plan into its API representation.
pub(crate) fn to_api(plan: &DomainPlan) -> ApiPlan {
    ApiPlan {
        system_disk: Some(to_disk_info(&plan.system)),
        wipe: plan.wipe,
        partitions: plan.partitions.iter().map(to_planned_partition).collect(),
    }
}

fn to_planned_partition(partition: &DomainPartition) -> ApiPartition {
    let (size_bytes, fill) = match partition.size {
        Size::Fixed(bytes) => (bytes, false),
        Size::Fill => (0, true),
    };

    ApiPartition {
        disk: partition.disk.clone(),
        role: partition.role.clone(),
        name: partition.name.clone(),
        size_bytes,
        fill,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_sizes_carry_their_byte_count() {
        // ARRANGE
        let partition = DomainPartition {
            disk: "/dev/sda".to_owned(),
            role: "EFI".to_owned(),
            name: "EFI".to_owned(),
            size: Size::Fixed(512),
        };

        // ACT
        let planned = to_planned_partition(&partition);

        // ASSERT
        assert_eq!(planned.disk, "/dev/sda");
        assert_eq!(planned.role, "EFI");
        assert_eq!(planned.size_bytes, 512);
        assert!(!planned.fill);
    }

    #[test]
    fn fill_partitions_have_no_byte_count() {
        // ARRANGE
        let partition = DomainPartition {
            disk: "/dev/sda".to_owned(),
            role: "EPHEMERAL".to_owned(),
            name: "EPHEMERAL".to_owned(),
            size: Size::Fill,
        };

        // ACT
        let planned = to_planned_partition(&partition);

        // ASSERT
        assert_eq!(planned.size_bytes, 0);
        assert!(planned.fill);
    }
}
