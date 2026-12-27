/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

const liveParents = new Set();

export function resolveGUMResponse(callID, allow) {
  for (const parent of liveParents) {
    try {
      parent.sendAsyncMessage("Aether:GUMResponse", { callID, allow });
    } catch (e) {}
  }
}

export class AetherWebRTCParent extends JSProcessActorParent {
  actorCreated() {
    liveParents.add(this);
  }

  didDestroy() {
    liveParents.delete(this);
  }

  receiveMessage(message) {
    if (message.name === "Aether:GUMRequest") {
      Services.obs.notifyObservers(
        null,
        "aether-permission-prompt",
        JSON.stringify(message.data || {})
      );
    }
    return null;
  }
}
