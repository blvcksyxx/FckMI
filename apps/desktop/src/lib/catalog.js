/** @typedef {{ codename: string, rom_name: string, version: string }} FirmwareSummary */

/** @template {FirmwareSummary} T @param {T[]} records @param {string} query @returns {T[]} */
export function filterFirmwareRecords(records, query) {
  const normalizedQuery = query.trim().toLocaleLowerCase();
  if (!normalizedQuery) return records;
  return records.filter((record) =>
    `${record.codename} ${record.rom_name} ${record.version}`
      .toLocaleLowerCase()
      .includes(normalizedQuery),
  );
}

/** @template {FirmwareSummary} T @param {T[]} records @param {string} codename @param {string} [query] @returns {T[]} Filter to exact device codename before applying the free-text search. */
export function filterFirmwareForDevice(records, codename, query = '') {
  if (!codename) return [];
  return filterFirmwareRecords(records.filter((record) => record.codename === codename), query);
}
