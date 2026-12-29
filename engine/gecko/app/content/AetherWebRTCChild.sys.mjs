/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

const pendingGUM = new Map();

export class AetherWebRTCChild extends JSProcessActorChild {
  observe(subject, topic, _data) {
    if (topic === "getUserMedia:request") {
      try {
        const callID = subject.callID;
        const constraints = subject.getConstraints ? subject.getConstraints() : {};
        const contentWindow = Services.wm.getOuterWindowWithId(subject.windowID);
        const origin = contentWindow?.document?.location?.origin || "This website";
        const devices = [];
        for (const d of subject.devices || []) {
          try {
            devices.push(d.QueryInterface(Ci.nsIMediaDevice));
          } catch (e) {}
        }
        const wantCam = !!constraints.video;
        const wantMic = !!constraints.audio;
        const vSrc = String(constraints.video?.mediaSource || "");
        const hasScreenDev = devices.some((d) =>
          ["screen", "window", "application", "browser"].includes(String(d.mediaSource || ""))
        );
        const wantScreen =
          hasScreenDev || ["screen", "window", "application", "browser"].includes(vSrc);
        const perm = wantScreen
          ? "screen"
          : wantCam && wantMic
            ? "camera-mic"
            : wantCam
              ? "camera"
              : wantMic
                ? "microphone"
                : "media";
        pendingGUM.set(callID, { devices, wantCam, wantMic, wantScreen });
        this.sendAsyncMessage("Aether:GUMRequest", {
          request_id: `gum:${callID}`,
          origin,
          permission: perm,
        });
      } catch (e) {}
    } else if (topic === "PeerConnection:request") {
      try {
        Services.obs.notifyObservers(null, "PeerConnection:response:allow", subject.callID);
      } catch (e) {}
    }
  }

  receiveMessage(message) {
    if (message.name === "Aether:GUMResponse") {
      const { callID, allow } = message.data || {};
      const pending = pendingGUM.get(callID);
      pendingGUM.delete(callID);
      if (!allow || !pending) {
        Services.obs.notifyObservers(null, "getUserMedia:response:deny", callID);
        return;
      }
      const allowed = Cc["@mozilla.org/array;1"].createInstance(Ci.nsIMutableArray);
      let pickedMic = false;
      let pickedCam = false;
      let pickedScreen = false;
      for (const dev of pending.devices) {
        if (pending.wantScreen && !pickedScreen) {
          const ms = String(dev.mediaSource || "");
          if (["screen", "window", "application", "browser"].includes(ms) || dev.type === "videoinput") {
            allowed.appendElement(dev);
            pickedScreen = true;
            continue;
          }
        }
        if (pending.wantMic && !pickedMic && dev.type === "audioinput") {
          allowed.appendElement(dev);
          pickedMic = true;
        }
        if (pending.wantCam && !pending.wantScreen && !pickedCam && dev.type === "videoinput") {
          allowed.appendElement(dev);
          pickedCam = true;
        }
      }
      if (allowed.length === 0 && pending.devices.length > 0) {
        allowed.appendElement(pending.devices[0]);
      }
      Services.obs.notifyObservers(allowed, "getUserMedia:response:allow", callID);
    }
  }
}
