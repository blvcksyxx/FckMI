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
