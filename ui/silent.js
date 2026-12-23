// Silent Tern: closes the ways around the proxy. Runs first in every page, frame and worker.
(function () {
  "use strict";
  var g = globalThis;
  // Workers have no document, and touching their location this early crashes the engine.
  if (g.document && /^http:\/\/ternui\./.test(g.location.href)) return;

  // WebRTC and WebTransport could reach this computer and the home network directly, past Tor.
  // The rest of the browser stays untouched: nothing about the computer is made up any more.
  ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCSessionDescription", "RTCIceCandidate",
    "WebTransport"].forEach(function (name) { try { delete g[name]; } catch (_) {} });
})();
