import test from 'node:test';
import assert from 'node:assert/strict';
import { filterFirmwareForDevice, filterFirmwareRecords } from '../src/lib/catalog.js';

const records = [
  { codename: 'mido', rom_name: 'MIUI 11 Global Stable', version: 'V11.0.2.0.NCFMIXM' },
  { codename: 'mido', rom_name: 'crDroid Android', version: '7.15' },
  { codename: 'nikel', rom_name: 'MIUI 11 China', version: 'V11.0.2.0' },
];

test('empty and whitespace search preserves the catalog', () => {
  assert.deepEqual(filterFirmwareRecords(records, ''), records);
  assert.deepEqual(filterFirmwareRecords(records, '  '), records);
});

test('search matches codename, ROM name, and version without case sensitivity', () => {
  assert.deepEqual(filterFirmwareRecords(records, 'CRDROID'), [records[1]]);
  assert.deepEqual(filterFirmwareRecords(records, 'V11.0.2.0'), [records[0], records[2]]);
  assert.deepEqual(filterFirmwareRecords(records, 'mido'), [records[0], records[1]]);
});

test('no-match search returns an empty list', () => {
  assert.deepEqual(filterFirmwareRecords(records, 'hyperos'), []);
});

test('device matching requires an exact codename and never falls back to another ROM', () => {
  assert.deepEqual(filterFirmwareForDevice(records, 'mido'), records.slice(0, 2));
  assert.deepEqual(filterFirmwareForDevice(records, 'nikel'), [records[2]]);
  assert.deepEqual(filterFirmwareForDevice(records, 'unknown'), []);
  assert.deepEqual(filterFirmwareForDevice(records, ''), []);
});
