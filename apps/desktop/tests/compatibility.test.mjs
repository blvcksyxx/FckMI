import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { filterDeviceProfiles } from '../src/lib/compatibility.js';
const index = JSON.parse(await readFile(new URL('../../../catalog/devices/index.json', import.meta.url), 'utf8'));
test('compatibility search matches marketing name, chipset, region and codename', () => {
  assert.equal(filterDeviceProfiles(index.devices, 'mido')[0].codename, 'mido');
  assert.ok(filterDeviceProfiles(index.devices, 'Snapdragon 625').some((row) => row.codename === 'mido'));
  assert.ok(filterDeviceProfiles(index.devices, 'India').length > 0);
  assert.ok(filterDeviceProfiles(index.devices, 'Note 17').some((row) => row.codename === 'mist'));
  assert.ok(filterDeviceProfiles(index.devices, 'moscow').some((row) => row.codename === 'iolite'));
  assert.ok(filterDeviceProfiles(index.devices, '24116RNC1I').some((row) => row.codename === 'warm'));
});
test('catalog has no MediaTek-only profiles and never claims unknown layout facts', () => {
  assert.ok(index.devices.every((row) => !/mediatek/i.test(row.soc)));
  assert.ok(index.devices.every((row) => ['a_only', 'ab', 'unknown'].includes(row.partition_scheme)));
  assert.ok(index.devices.every((row) => row.support_status === 'experimental' || row.codename === 'mido'));
  assert.ok(index.devices.every((row) => row.avb === 'unknown' && row.anti_rollback === 'unknown'));
  assert.ok(index.devices.every((row) => row.firmware_catalog.edl_programmers.length === 0));
  assert.ok(index.devices.every((row) => row.allowed_partitions.length === 0));
  assert.ok(index.devices.every((row) => !row.allowed_operations.some((operation) => operation.endsWith('.flash') || operation.endsWith('.restore'))));
});

test('app and website consume byte-identical compatibility data', async () => {
  const appCopy = JSON.parse(await readFile(new URL('../src/data/devices.json', import.meta.url), 'utf8'));
  const siteCopy = JSON.parse(await readFile(new URL('../../../website/devices.json', import.meta.url), 'utf8'));
  assert.deepEqual(appCopy, index);
  assert.deepEqual(siteCopy, index);
});
