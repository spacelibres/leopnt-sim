import assert from "node:assert/strict";
import {test} from "node:test";
import {readFileSync} from "node:fs";
import {loadOrbitIndex, flightOrbitRows} from "../web/reports/archived-replay.mjs";
import {selectTrackingChannels, scheduleFlightEpoch} from "../web/reports/dynamic-selection.mjs";
import {tangentFrame} from "../web/reports/navigation.mjs";
import {mountedModel, mountTrajectory} from "../web/reports/antenna-fem.mjs";
import {mission, scenario} from "../web/reports/flight-model.mjs";
import {code5PortSettings, code5TransmitterInput} from "../web/reports/code5-port.mjs";
import {mountAtDelay} from "../web/reports/light-time.mjs";

const read = name => readFileSync(new URL("../web/reports/"+name,import.meta.url));
const base = JSON.parse(read("overlap-flight.json"));
const templates = code5TransmitterInput(JSON.parse(read("four-code5-diagnostic.json"))).snapshots[0].channels;
const catalogue = await loadOrbitIndex(async name => new Response(read(name)));
const frame = tangentFrame(base.anchor_ecef_m);
const model = mountedModel(code5PortSettings.antenna);
const body = mission(scenario);
const trajectory = mountTrajectory(body, model);
const at = mountAtDelay(trajectory, 120, body.duration);
const job = {catalogue, base, raw:base.epochs[2], frame, mount:trajectory(120), model, mountAt:at, templates};

test("sky scheduling follows the mount at arrival and handles missing source evidence", async () => {
  const initial = await scheduleFlightEpoch(job);
  assert.equal(initial.selected.length, templates.length);
  assert.ok(initial.report.passed > initial.selected.length);
  assert.equal(initial.report.assessed, initial.report.examined);
  const names = initial.selected.map(r => r.source.object);
  assert.equal(new Set(names).size, names.length);
  const rotated = (...args) => {
    const m = at(...args);
    return {...m, axes:[m.axes[0], m.axes[1].map(x=>-x), m.axes[2].map(x=>-x)]};
  };
  const turned = await scheduleFlightEpoch({...job, mountAt:rotated, previous:initial.assignments});
  assert.ok(turned.selected.every(r => !names.includes(r.source.object)));
  assert.deepEqual(turned.report.released.sort(), [...names].sort());
  const repeat = await scheduleFlightEpoch({...job,previous:initial.assignments,previousDecoded:new Set(names)});
  assert.deepEqual(repeat.assignments, initial.assignments);
  await assert.rejects(scheduleFlightEpoch({...job, templates:[]}), /模板/);
  await assert.rejects(scheduleFlightEpoch({...job, mount:null}), /姿态/);
  await assert.rejects(scheduleFlightEpoch({...job, catalogue:null}), /OCM/);
  await assert.rejects(flightOrbitRows(catalogue, base.epochs[2].utc.replace(".000000Z",".000000001Z")), /OCM/);
});

test("only eligible candidates fill channels and a failed acquisition can be replaced or reacquired", () => {
  const directions = [[1,0,0],[0,1,0],[0,0,1],[-1,0,0],[0,-1,0]];
  const rows = directions.map((direction,i) => ({tick:i, source:{object:String(i)}, direction,power:1}));
  const missed = new Set(["0"]);
  assert.deepEqual(selectTrackingChannels([],5,10),[]);
  assert.equal(selectTrackingChannels(rows.slice(0,3),5,1).length,3);
  const replacement = selectTrackingChannels(rows,4,1,new Set(),missed);
  assert.ok(replacement.every(r=>r.source.object!=="0"));
  assert.equal(selectTrackingChannels(rows,5,1,new Set(),missed).length,5);
});
