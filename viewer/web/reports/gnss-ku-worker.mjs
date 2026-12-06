import {
  prepareGnssKuTransmitter, generateGnssKuWindow, receiveGnssKuWindow,
} from "./navigation-core.mjs";

const transmitter = new URL(self.location).searchParams.get("role") === "transmitter";
const stamp = () => performance.timeOrigin + performance.now();
self.onmessage = ({data}) => {
  const started_ms = stamp();
  try {
    if (transmitter && data.setup) {
      const info = prepareGnssKuTransmitter(data);
      self.postMessage({kind:"prepared", info});
    } else if (transmitter) {
      const {iq, ...timing} = generateGnssKuWindow(data.period);
      self.postMessage({
        kind:"waveform", period:data.period, iq, timing,
        started_ms, finished_ms:stamp(),
      }, [iq]);
    } else {
      const result = receiveGnssKuWindow(data.iq, data.first_sample, data.clock_gps_ns);
      self.postMessage({kind:"solution", period:data.period, result, started_ms, finished_ms:stamp()});
    }
  } catch (error) {
    self.postMessage({kind:"error", period:data.period, reason:error.message, started_ms, finished_ms:stamp()});
  }
};
self.postMessage({kind:"loaded"});
