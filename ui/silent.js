// Silent Tern: hides the real computer from page scripts. Runs first in every page, frame and worker.
(function () {
  "use strict";
  var P = __PERSONA__;
  var g = globalThis;
  // Workers have no document, and touching their location this early crashes the engine.
  if (g.document && /^http:\/\/ternui\./.test(g.location.href)) return;

  // The way around the proxy stays closed in both modes: no page learns this computer's address.
  ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCSessionDescription", "RTCIceCandidate",
    "WebTransport"].forEach(function (name) { try { delete g[name]; } catch (_) {} });

  if (P.plain) return;

  // ---- everything replaced below has to look built in: same name, same number of arguments,
  // same [native code] text, and no function the page could recognise as a wrapper.
  var names = new WeakMap();
  var realToString = Function.prototype.toString;
  var toString = { toString() { return names.get(this) || realToString.call(this); } }.toString;
  names.set(toString, "function toString() { [native code] }");
  Object.defineProperty(Function.prototype, "toString", { value: toString, writable: true, configurable: true });
  function hide(fn, name, length) {
    names.set(fn, "function " + name + "() { [native code] }");
    if (name) Object.defineProperty(fn, "name", { value: name, configurable: true });
    if (typeof length === "number") Object.defineProperty(fn, "length", { value: length, configurable: true });
    return fn;
  }
  function make_getter(name, read) {
    return Object.getOwnPropertyDescriptor({ get [name]() { return read(); } }, name).get;
  }
  function make_setter(name, write) {
    return Object.getOwnPropertyDescriptor({ set [name](value) { write(value); } }, name).set;
  }
  // A value on an interface prototype, exactly where the engine keeps it.
  function getter(proto, name, value) {
    if (!proto || !Object.prototype.hasOwnProperty.call(proto, name)) return;
    Object.defineProperty(proto, name, {
      get: hide(make_getter(name, function () { return value; }), "get " + name),
      configurable: true, enumerable: true,
    });
  }
  function wrap(proto, name, make) {
    if (!proto || !Object.prototype.hasOwnProperty.call(proto, name)) return;
    var real = proto[name];
    if (typeof real !== "function") return;
    var fn = { [name]() { return make(real, this, arguments); } }[name];
    Object.defineProperty(proto, name, {
      value: hide(fn, name, real.length), writable: true, configurable: true, enumerable: true,
    });
  }
  // Window values like outerWidth can be overwritten by a page; the engine's own can be too.
  function replaceable(name, read) {
    var set = make_setter(name, function (value) {
      Object.defineProperty(g, name, { value: value, writable: true, enumerable: true, configurable: true });
    });
    Object.defineProperty(g, name, {
      get: hide(make_getter(name, read), "get " + name), set: hide(set, "set " + name),
      configurable: true, enumerable: true,
    });
  }

  // ---- computer. Only things that would name this machine are replaced; everything else a
  // browser offers stays as it is, because a missing feature is as easy to spot as a wrong one.
  var nav = (g.Navigator || g.WorkerNavigator || {}).prototype;
  getter(nav, "hardwareConcurrency", P.cores);
  getter(nav, "deviceMemory", P.memory);
  getter(nav, "platform", P.platform);

  if (g.Screen) {
    getter(Screen.prototype, "width", P.width);
    getter(Screen.prototype, "height", P.height);
    getter(Screen.prototype, "availWidth", P.width);
    getter(Screen.prototype, "availHeight", P.height - 40);
    getter(Screen.prototype, "availLeft", 0);
    getter(Screen.prototype, "availTop", 0);
    getter(Screen.prototype, "isExtended", false);
    ["screenX", "screenY", "screenLeft", "screenTop"].forEach(function (name) {
      Object.defineProperty(g, name, {
        get: hide(make_getter(name, function () { return 0; }), "get " + name),
        configurable: true, enumerable: true,
      });
    });
    // A normal browser window with its frame; never larger than the made-up screen.
    replaceable("outerWidth", function () { return Math.min(g.innerWidth + 16, P.width); });
    replaceable("outerHeight", function () { return Math.min(g.innerHeight + 86, P.height); });
  }

  // ---- lists that would name hardware or software of this computer. They keep their real
  // interfaces and only say something ordinary: a desktop PC with a battery, sound in and out,
  // US voices and no WebGPU adapter.
  var media = null;
  if (g.MediaDevices) {
    wrap(MediaDevices.prototype, "enumerateDevices", function () {
      if (!media) {
        media = [["audioinput", "default"], ["audioinput", "communications"],
          ["audiooutput", "default"], ["audiooutput", "communications"]].map(function (item) {
          var info = Object.create(g.MediaDeviceInfo ? MediaDeviceInfo.prototype : Object.prototype);
          Object.defineProperty(info, "kind", { value: item[0], enumerable: true });
          Object.defineProperty(info, "label", { value: "", enumerable: true });
          Object.defineProperty(info, "deviceId", { value: "", enumerable: true });
          Object.defineProperty(info, "groupId", { value: "", enumerable: true });
          return info;
        });
      }
      return Promise.resolve(media.slice());
    });
  }
  var voices = null;
  if (g.SpeechSynthesis) {
    wrap(SpeechSynthesis.prototype, "getVoices", function () {
      if (!voices) {
        voices = [
          ["Microsoft David - English (United States)", "en-US", true, true],
          ["Microsoft Mark - English (United States)", "en-US", true, false],
          ["Microsoft Zira - English (United States)", "en-US", true, false],
          ["Google US English", "en-US", false, false],
        ].map(function (item) {
          var voice = Object.create(g.SpeechSynthesisVoice ? SpeechSynthesisVoice.prototype : Object.prototype);
          Object.defineProperty(voice, "voiceURI", { value: item[0], enumerable: true });
          Object.defineProperty(voice, "name", { value: item[0], enumerable: true });
          Object.defineProperty(voice, "lang", { value: item[1], enumerable: true });
          Object.defineProperty(voice, "localService", { value: item[2], enumerable: true });
          Object.defineProperty(voice, "default", { value: item[3], enumerable: true });
          return voice;
        });
      }
      return voices.slice();
    });
  }
  var battery = null;
  if (g.BatteryManager) {
    wrap(nav, "getBattery", function () {
      if (!battery) {
        battery = Object.create(BatteryManager.prototype);
        var state = { charging: true, chargingTime: 0, dischargingTime: Infinity, level: 1,
          onchargingchange: null, onchargingtimechange: null, ondischargingtimechange: null, onlevelchange: null };
        Object.keys(state).forEach(function (key) {
          Object.defineProperty(battery, key, { value: state[key], writable: true, enumerable: true, configurable: true });
        });
      }
      return Promise.resolve(battery);
    });
  }
  if (g.GPU) {
    // WebGPU would hand out the real graphics card; "no adapter" is what a blocked GPU answers.
    wrap(GPU.prototype, "requestAdapter", function () { return Promise.resolve(null); });
  }

  // ---- graphics and sound fingerprints: one small, fixed change per session, never visible.
  function noise(i) {
    var x = Math.imul(i ^ P.seed, 0x9E3779B1);
    x ^= x >>> 15; x = Math.imul(x, 0x85EBCA6B); x ^= x >>> 13;
    return x >>> 0;
  }
  // The place decides, not the call, and a bit is set instead of flipped: reading a pixel again,
  // directly or from a picture of it, gives the same value. Only fully opaque pixels are touched:
  // empty ones would show the change, and half-transparent ones do not survive every way of
  // storing a picture unchanged.
  function mark(data, p, x, y) {
    if (data[p + 3] !== 255) return;
    var n = noise(y * 65536 + x);
    if (n % 23 !== 0) return;
    var at = p + ((n >>> 9) % 3);
    data[at] = (data[at] & 254) | ((n >>> 8) & 1);
  }
  function stir(data, width, x0, y0) {
    for (var i = 0, count = data.length >> 2; i < count; i++) {
      mark(data, i << 2, x0 + (i % width), y0 + ((i / width) | 0));
    }
  }
  [g.CanvasRenderingContext2D, g.OffscreenCanvasRenderingContext2D].forEach(function (Ctx) {
    if (!Ctx) return;
    wrap(Ctx.prototype, "getImageData", function (real, self, args) {
      var image = real.apply(self, args);
      stir(image.data, image.width, args[0] | 0, args[1] | 0);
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
    var debug_info = new WeakSet();
    wrap(Gl.prototype, "getExtension", function (real, self, args) {
      var extension = real.apply(self, args);
      if (extension && typeof args[0] === "string" && args[0].toLowerCase() === "webgl_debug_renderer_info") debug_info.add(self);
      return extension;
    });
    wrap(Gl.prototype, "getParameter", function (real, self, args) {
      // The engine answers these two only after the page asked for the extension; before that
      // they are null, and saying more than the engine would is a giveaway of its own.
      if (debug_info.has(self)) {
        if (args[0] === 0x9245) return P.gpuVendor;
        if (args[0] === 0x9246) return P.gpu;
      }
      return real.apply(self, args);
    });
    wrap(Gl.prototype, "readPixels", function (real, self, args) {
      real.apply(self, args);
      var pixels = args[6];
      // RGBA8 is what fingerprints read; other formats stay untouched.
      if (pixels instanceof Uint8Array && args[4] === 0x1908 && args[5] === 0x1401) {
        var w = args[2] | 0, h = args[3] | 0, x0 = args[0] | 0, y0 = args[1] | 0;
        var stride = w * 4;
        try {
          var align = self.getParameter(self.PACK_ALIGNMENT) | 0;
          if (align > 4) stride = Math.ceil(w * 4 / align) * align;
        } catch (_) {}
        var bufferWidth = self.drawingBufferWidth, bufferHeight = self.drawingBufferHeight;
        for (var row = 0; row < h; row++) {
          if (y0 + row >= bufferHeight) break;
          // readPixels counts rows from the bottom; the picture of it starts at the top.
          var y = bufferHeight - 1 - (y0 + row);
          for (var col = 0; col < w && x0 + col < bufferWidth; col++) {
            var p = row * stride + col * 4;
            if (p + 4 <= pixels.length) mark(pixels, p, x0 + col, y);
          }
        }
      }
    });
  });
  if (g.AudioBuffer) {
    var real_channel = AudioBuffer.prototype.getChannelData;
    var channels = new WeakSet();
    function shift(sample) { return (noise(sample) % 200 - 100) * 1e-9; }
    wrap(AudioBuffer.prototype, "getChannelData", function (real, self, args) {
      var data = real.apply(self, args);
      if (!channels.has(data)) {
        channels.add(data);
        for (var i = 0; i < data.length; i += 97) data[i] += shift(i);
      }
      return data;
    });
    wrap(AudioBuffer.prototype, "copyFromChannel", function (real, self, args) {
      real.apply(self, args);
      var dest = args[0], offset = args[2] | 0;
      if (!(dest instanceof Float32Array) || !dest.length) return;
      var channel;
      try { channel = real_channel.call(self, args[1] | 0); } catch (_) { return; }
      if (channels.has(channel)) return;            // getChannelData already changed this one
      for (var i = 0; i < dest.length; i++) {
        var sample = offset + i;
        if (sample % 97 === 0) dest[i] += shift(sample);
      }
    });
  }
})();
