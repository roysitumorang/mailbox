// The server makes the whole page. This file adds what needs no new page: the
// tabs, the buttons, times in your own time zone, and new messages.

const article = document.getElementById("message");
const messageID = article.dataset.id; // undefined when no message is open

// see refreshList
let isLoading = false;
let mustLoadAgain = false;

async function call(method, path, body) {
  const response = await fetch(path, { method, body: body && JSON.stringify(body) });
  if (!response.ok) {
    throw new Error(`${method} ${path}: ${response.status}`);
  }
}

// Times

function showLocalTimes(root) {
  const today = new Date().toDateString();
  for (const element of root.querySelectorAll("time")) {
    const time = new Date(element.dateTime);
    element.title = time.toLocaleString();
    if (element.closest("article")) {
      element.textContent = time.toLocaleString();
    } else if (time.toDateString() === today) {
      element.textContent = time.toLocaleTimeString([], { timeStyle: "short" });
    } else {
      element.textContent = time.toLocaleDateString();
    }
  }
}
showLocalTimes(document);

// Tabs

const tabs = [...document.querySelectorAll('[role="tab"]')];

function openTab(chosen) {
  for (const tab of tabs) {
    const isChosen = tab === chosen;
    tab.setAttribute("aria-selected", isChosen);
    const view = document.getElementById(tab.getAttribute("aria-controls"));
    view.hidden = !isChosen;
    const source = view.querySelector("[data-src]");
    if (isChosen && source) {
      fetch(source.dataset.src)
        .then((response) => response.text())
        .then((text) => { source.textContent = text; });
      source.removeAttribute("data-src"); // only once
    }
  }
}
for (const tab of tabs) {
  tab.addEventListener("click", () => openTab(tab));
}
if (tabs.length > 0) {
  openTab(tabs[0]);
}

// Width and remote images

const frame = document.querySelector("iframe");
const widths = [...document.querySelectorAll("[data-width]")];
for (const button of widths) {
  button.addEventListener("click", () => {
    frame.style.width = button.dataset.width;
    for (const other of widths) {
      other.setAttribute("aria-pressed", other === button);
    }
  });
}
const loadImages = document.getElementById("load-images");
loadImages?.addEventListener("click", () => {
  frame.src += "?remote_images=true";
  loadImages.remove();
});

// Read, unread and delete

if (messageID && article.dataset.read === "false") {
  call("PATCH", `/v1/messages/${messageID}`, { is_read: true }).then(() => refreshList());
}
document.getElementById("mark-unread")?.addEventListener("click", async () => {
  await call("PATCH", `/v1/messages/${messageID}`, { is_read: false });
  location.href = "/" + location.search;
});
document.getElementById("delete")?.addEventListener("click", async () => {
  await call("DELETE", `/v1/messages/${messageID}`);
  location.href = "/" + location.search;
});
document.getElementById("delete-all").addEventListener("click", async () => {
  if (confirm("Delete all messages? This can't be undone.")) {
    await call("DELETE", "/v1/messages");
    location.href = "/";
  }
});

// New messages: asks the server for the same page and takes the list out of it

async function refreshList() {
  if (isLoading) { // many emails can arrive at once
    mustLoadAgain = true;
    return;
  }
  isLoading = true;
  try {
    const response = await fetch(location.href);
    const page = new DOMParser().parseFromString(await response.text(), "text/html");
    const list = document.getElementById("list");
    const focused = list.contains(document.activeElement) && document.activeElement.getAttribute("href");
    showLocalTimes(page.getElementById("list"));
    list.replaceChildren(...page.getElementById("list").childNodes);
    document.title = page.title;
    if (focused) { // for people who use the keyboard
      list.querySelector(`a[href="${CSS.escape(focused)}"]`)?.focus();
    }
  } finally {
    isLoading = false;
  }
  if (mustLoadAgain) {
    mustLoadAgain = false;
    refreshList();
  }
}

const events = new EventSource("/v1/events");
// Also after a lost connection. Something can have changed before it was open.
events.addEventListener("open", refreshList);
for (const name of ["message_created", "message_updated", "message_deleted", "messages_deleted", "messages_missed"]) {
  events.addEventListener(name, refreshList);
}
