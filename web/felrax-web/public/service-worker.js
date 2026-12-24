self.addEventListener("message", event => {
  if (event.data?.type !== "felrax-show-notification") return;

  const { title, body, id, icon, url, createdAt } = event.data;
  if (
    !Number.isFinite(createdAt) ||
    createdAt <= 0 ||
    Date.now() - createdAt * 1000 > 15 * 60 * 1000
  ) return;
  event.waitUntil(self.registration.showNotification(title, {
    body,
    icon,
    tag: id,
    renotify: false,
    data: { url },
  }));
});

self.addEventListener("notificationclick", event => {
  event.notification.close();
  const target = event.notification.data?.url || self.registration.scope;
  const scope = new URL(self.registration.scope);
  event.waitUntil(self.clients.matchAll({ type: "window", includeUncontrolled: true }).then(clients => {
    for (const client of clients) {
      const clientUrl = new URL(client.url);
      if (
        clientUrl.origin === scope.origin &&
        clientUrl.pathname.startsWith(scope.pathname)
      ) {
        return client.focus();
      }
    }
    return self.clients.openWindow(target);
  }));
});
