// Silent Tern: hides the real computer from page scripts. Runs first in every page, frame and worker.
(function () {
  "use strict";
  var P = __PERSONA__;
  var g = globalThis;
  // Workers have no document, and touching their location this early crashes the engine.
  if (g.document && /^http:\/\/ternui\./.test(g.location.href)) return;

  if (P.plain) {
    // The made-up PC is off. Only the ways around the proxy stay closed.
    ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCSessionDescription", "RTCIceCandidate",
      "WebTransport"].forEach(function (name) { try { delete g[name]; } catch (_) {} });
    return;
  }

  // Replaced functions keep looking native.
  var names = new WeakMap();
  var realToString = Function.prototype.toString;
  var toString = { toString() { return names.get(this) || realToString.call(this); } }.toString;
  names.set(toString, "function toString() { [native code] }");
  Object.defineProperty(Function.prototype, "toString", { value: toString, writable: true, configurable: true });
  function hide(fn, name) { names.set(fn, "function " + name + "() { [native code] }"); return fn; }

  function getter(proto, name, value) {
    if (!proto || !(name in proto)) return;
    var get = Object.getOwnPropertyDescriptor({ get [name]() { return value; } }, name).get;
    Object.defineProperty(proto, name, { get: hide(get, "get " + name), configurable: true, enumerable: true });
  }
  function wrap(proto, name, make) {
    if (!proto || typeof proto[name] !== "function") return;
    var real = proto[name];
    var fn = { [name]() { return make(real, this, arguments); } }[name];
    Object.defineProperty(proto, name, { value: hide(fn, name), writable: true, configurable: true, enumerable: true });
  }
  function remove(obj, name) { try { if (obj) delete obj[name]; } catch (_) {} }

  // ---- computer
  var nav = (g.Navigator || g.WorkerNavigator || {}).prototype;
  getter(nav, "hardwareConcurrency", P.cores);
  getter(nav, "deviceMemory", P.memory);
  getter(nav, "platform", P.platform);
  getter(nav, "maxTouchPoints", 0);
  getter(nav, "doNotTrack", "1");
  ["connection", "getBattery", "gpu", "bluetooth", "usb", "serial", "hid", "keyboard", "getGamepads",
    "requestMIDIAccess", "getInstalledRelatedApps"].forEach(function (name) { remove(nav, name); });
  remove(g, "queryLocalFonts");
  remove(g, "getScreenDetails");

  if (g.Screen) {
    getter(Screen.prototype, "width", P.width);
    getter(Screen.prototype, "height", P.height);
    getter(Screen.prototype, "availWidth", P.width);
    getter(Screen.prototype, "availHeight", P.height - 40);
    getter(Screen.prototype, "availLeft", 0);
    getter(Screen.prototype, "availTop", 0);
    getter(Screen.prototype, "isExtended", false);
    ["screenX", "screenY", "screenLeft", "screenTop"].forEach(function (name) { getter(g, name, 0); });
    Object.defineProperty(g, "outerWidth", { get: hide(function () { return g.innerWidth; }, "get outerWidth"), configurable: true });
    Object.defineProperty(g, "outerHeight", { get: hide(function () { return g.innerHeight + 86; }, "get outerHeight"), configurable: true });
  }

  // ---- ways around the proxy
  ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCSessionDescription", "RTCIceCandidate",
    "WebTransport"].forEach(function (name) { remove(g, name); });
  if (g.MediaDevices) {
    wrap(MediaDevices.prototype, "enumerateDevices", function () { return Promise.resolve([]); });
  }
  if (g.speechSynthesis) wrap(Object.getPrototypeOf(g.speechSynthesis), "getVoices", function () { return []; });

  // ---- graphics and sound fingerprints: the same small change everywhere within one session
  function noise(i) {
    var x = Math.imul(i ^ P.seed, 0x9E3779B1);
    x ^= x >>> 15; x = Math.imul(x, 0x85EBCA6B); x ^= x >>> 13;
    return x >>> 0;
  }
  function stir(data) {
    for (var i = 0; i < data.length; i += 4) {
      // leave empty pixels alone, otherwise it would be visible
      if (data[i + 3] !== 0 && noise(i) % 23 === 0) data[i + noise(i + 1) % 3] ^= 1;
    }
  }
  [g.CanvasRenderingContext2D, g.OffscreenCanvasRenderingContext2D].forEach(function (Ctx) {
    if (!Ctx) return;
    wrap(Ctx.prototype, "getImageData", function (real, self, args) {
      var image = real.apply(self, args);
      stir(image.data);
      return image;
    });
  });
  function disturbed(canvas) {
    // Work on a copy, the visible canvas stays as it is.
    try {
      if (!canvas.width || !canvas.height || canvas.width * canvas.height > 16e6) return canvas;
      var copy = g.document ? document.createElement("canvas") : new OffscreenCanvas(canvas.width, canvas.height);
      copy.width = canvas.width;
      copy.height = canvas.height;
      var ctx = copy.getContext("2d");
      ctx.drawImage(canvas, 0, 0);
      ctx.putImageData(ctx.getImageData(0, 0, copy.width, copy.height), 0, 0);
      return copy;
    } catch (_) { return canvas; }
  }
  if (g.HTMLCanvasElement) {
    wrap(HTMLCanvasElement.prototype, "toDataURL", function (real, self, args) { return real.apply(disturbed(self), args); });
    wrap(HTMLCanvasElement.prototype, "toBlob", function (real, self, args) { return real.apply(disturbed(self), args); });
  }
  if (g.OffscreenCanvas) {
    wrap(OffscreenCanvas.prototype, "convertToBlob", function (real, self, args) { return real.apply(disturbed(self), args); });
  }
  [g.WebGLRenderingContext, g.WebGL2RenderingContext].forEach(function (Gl) {
    if (!Gl) return;
    wrap(Gl.prototype, "getParameter", function (real, self, args) {
      if (args[0] === 0x9245) return P.gpuVendor;
      if (args[0] === 0x9246) return P.gpu;
      return real.apply(self, args);
    });
    wrap(Gl.prototype, "readPixels", function (real, self, args) {
      real.apply(self, args);
      if (args[6] instanceof Uint8Array) stir(args[6]);
    });
  });
  if (g.AudioBuffer) {
    var touched = new WeakSet();
    wrap(AudioBuffer.prototype, "getChannelData", function (real, self, args) {
      var data = real.apply(self, args);
      if (!touched.has(data)) {
        touched.add(data);
        for (var i = 0; i < data.length; i += 97) data[i] += (noise(i) % 200 - 100) * 1e-9;
      }
      return data;
    });
  }
})();
