let serviceWorkerRegistration = null;
const browserTabs = new Map();
const seenNotifications = new Set();
const MAX_NOTIFICATION_AGE_MS = 15 * 60 * 1000;
const tabId = globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`;
const channel = typeof BroadcastChannel === "undefined"
  ? null
  : new BroadcastChannel("felrax-web-tabs");
let notificationToggleRect = null;
let notificationToggleRequestsPermission = false;

function requestNotificationPermissionFromToggle(event) {
  if (
    !event.isTrusted ||
    event.button !== 0 ||
    !notificationToggleRequestsPermission ||
    !notificationToggleRect ||
    typeof Notification === "undefined" ||
    Notification.permission !== "default"
  ) return;

  const { left, top, right, bottom } = notificationToggleRect;
  if (
    event.clientX < left || event.clientX > right ||
    event.clientY < top || event.clientY > bottom
  ) return;

  notificationToggleRequestsPermission = false;
  console.info("Requesting Felrax browser notification permission from the Notifications switch");
  try {
    Notification.requestPermission().then(permission => {
      globalThis.dispatchEvent(new CustomEvent("felrax-notification-permission", {
        detail: permission,
      }));
    }).catch(error => {
      console.error("Felrax notification permission request failed", error);
    });
  } catch (error) {
    console.error("Felrax notification permission request failed", error);
  }
}

function isVisible() {
  return document.visibilityState === "visible" && document.hasFocus();
}

function publishTabState() {
  if (!channel) return;
  const visible = isVisible();
  browserTabs.set(tabId, { visible, seenAt: Date.now() });
  channel.postMessage({ type: "tab-state", id: tabId, visible, seenAt: Date.now() });
}

function rememberNotification(id) {
  if (!id || seenNotifications.has(id)) return false;
  seenNotifications.add(id);
  if (seenNotifications.size > 256) {
    seenNotifications.delete(seenNotifications.values().next().value);
  }
  return true;
}

function notificationTabIsLeader() {
  const now = Date.now();
  const activeTabs = [tabId];
  for (const [id, state] of browserTabs) {
    if (now - state.seenAt > 8_000) {
      browserTabs.delete(id);
    } else if (id !== tabId) {
      if (state.visible) return false;
      activeTabs.push(id);
    }
  }
  return activeTabs.sort()[0] === tabId;
}

async function showNotification(notification) {
  const id = notification?.id || `felrax-${Date.now()}-${Math.random()}`;
  if (!notification?.title) return;
  const createdAt = Number(notification.createdAt);
  if (!Number.isFinite(createdAt) || createdAt <= 0 || Date.now() - createdAt * 1000 > MAX_NOTIFICATION_AGE_MS) {
    console.debug("Felrax browser notification skipped", {
      reason: "stale-or-missing-timestamp",
      createdAt: notification.createdAt,
    });
    return;
  }
  if (typeof Notification === "undefined" || Notification.permission !== "granted") {
    console.debug("Felrax browser notification skipped", {
      reason: "permission-unavailable",
      permission: typeof Notification === "undefined" ? "unsupported" : Notification.permission,
    });
    return;
  }
  if (isVisible()) {
    console.debug("Felrax browser notification skipped", {
      reason: "Felrax tab has focus",
      visibility: document.visibilityState,
      focused: document.hasFocus(),
    });
    rememberNotification(id);
    return;
  }
  if (!notificationTabIsLeader()) {
    console.debug("Felrax browser notification skipped", { reason: "another Felrax tab is active" });
    rememberNotification(id);
    return;
  }
  if (!rememberNotification(id)) {
    return;
  }

  const message = {
    type: "felrax-show-notification",
    title: notification.title,
    body: notification.body ?? "",
    createdAt,
    id,
    icon: new URL("favicon.png?v=3", document.baseURI).href,
    url: location.href,
  };
  channel?.postMessage({ type: "notification", id: message.id });
  try {
    const registration = serviceWorkerRegistration ?? (
      "serviceWorker" in navigator
        ? await Promise.race([
          navigator.serviceWorker.ready,
          new Promise(resolve => setTimeout(() => resolve(null), 2_000)),
        ])
        : null
    );
    serviceWorkerRegistration = registration;
    if (registration?.active) {
      registration.active.postMessage(message);
      return;
    }
    new Notification(message.title, {
      body: message.body,
      icon: message.icon,
      tag: message.id,
    });
  } catch (error) {
    console.warn("Unable to show Felrax browser notification", error);
  }
}

export function installBrowserNotifications() {
  globalThis.felraxBrowserNotificationPermission = () =>
    typeof Notification === "undefined" ? "unsupported" : Notification.permission;
  globalThis.felraxHideBrowserNotificationToggle = () => {
    notificationToggleRect = null;
    notificationToggleRequestsPermission = false;
  };
  globalThis.felraxPositionBrowserNotificationToggle = (
    left,
    top,
    width,
    height,
    requestPermissionOnClick,
  ) => {
    if (typeof Notification === "undefined" || Notification.permission !== "default") {
      globalThis.felraxHideBrowserNotificationToggle();
      return;
    }
    if (width <= 0 || height <= 0) {
      globalThis.felraxHideBrowserNotificationToggle();
      return;
    }
    notificationToggleRect = {
      left,
      top,
      right: left + width,
      bottom: top + height,
    };
    notificationToggleRequestsPermission = requestPermissionOnClick;
  };
  // Ask for permission during the DOM click to preserve the browser's user activation.
  document.addEventListener("click", requestNotificationPermissionFromToggle, true);

  if ("serviceWorker" in navigator) {
    const workerUrl = new URL("service-worker.js", document.baseURI);
    void navigator.serviceWorker.register(workerUrl)
      .then(registration => {
        serviceWorkerRegistration = registration;
      })
      .catch(error => console.warn("Unable to register Felrax notification worker", error));
  }

  channel?.addEventListener("message", event => {
    const message = event.data;
    if (message?.type === "tab-state") {
      browserTabs.set(message.id, { visible: message.visible, seenAt: message.seenAt });
    } else if (message?.type === "notification" && message.id) {
      rememberNotification(message.id);
    }
  });
  document.addEventListener("visibilitychange", publishTabState);
  globalThis.addEventListener("focus", publishTabState);
  globalThis.addEventListener("blur", publishTabState);
  publishTabState();
  setInterval(publishTabState, 2_000);
  globalThis.addEventListener("felrax-notification", event => showNotification(event.detail));
}
