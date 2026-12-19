export function profileAllows(profiles, codename, operation) {
  if (!codename) return false;
  const profile = profiles.find((item) => item.codename === codename || item.codename_aliases?.includes(codename));
  return profile?.allowed_operations?.includes(operation) ?? false;
}

export function firmwareDownloadEnabled(record) {
  return typeof record?.sha256 === 'string' && /^[a-f0-9]{64}$/i.test(record.sha256);
}

export function fastbootPlanAllowed(plan, profiles) {
  if (!plan?.dry_run || !Array.isArray(plan.actions) || plan.actions.length === 0) return false;
  const profile = profiles.find((item) => item.codename === plan.expected_codename
    || item.codename_aliases?.includes(plan.expected_codename));
  if (!profile) return false;
  return plan.actions.every((action) => {
    const operation = {
      flash: plan.operation,
      erase: 'fastboot.erase',
      wipe_userdata: 'fastboot.wipe_data',
      set_active_slot: 'fastboot.set_active',
      reboot: 'fastboot.reboot'
    }[action.kind];
    if (!operation) return false;
    if (!profile.allowed_operations?.includes(operation)) return false;
    if (['flash', 'erase', 'wipe_userdata'].includes(action.kind)) {
      return profile.allowed_partitions?.some((partition) => partition.toLowerCase() === action.partition.toLowerCase()) ?? false;
    }
    return true;
  });
}

export function fastbootReviewAllowed(review, profiles) {
  return fastbootPlanAllowed(review.plan, profiles)
    && (!review.rom_preflight || review.rom_preflight.blockers.length === 0);
}
