export function filterDeviceProfiles(rows, query = '') {
  const needle = query.trim().toLocaleLowerCase();
  if (!needle) return rows;
  return rows.filter((row) => [row.codename, ...(row.codename_aliases ?? []), row.soc, ...(row.marketing_names ?? []), ...(row.regions ?? []), ...(row.model_numbers ?? [])].join(' ').toLocaleLowerCase().includes(needle));
}
