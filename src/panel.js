(() => {
    if (location.hostname !== "zuujis.com" || location.origin !== "https://zuujis.com") return;
    const prefix = "https://zuujis.com/app-shell/__NONCE__/";
    const assign = location.assign.bind(location);
    const listen = Function.prototype.call.bind(EventTarget.prototype.addEventListener);
    const settings = new Set(["update-password", "browser-sessions", "two-factor", "passkeys", "delete-account"]);
    let panel;
    let displayed;
    const disabled = new Set();

    function actions(path) {
        if (["/login", "/two-factor-challenge", "/app-sign-in/finish"].includes(path)) return ["signin"];
        if (path === "/register") return ["open/register", "signin"];
        if (path === "/forgot-password" || path.startsWith("/reset-password/")) return ["open/forgot-password", "signin"];
        if (path === "/admin" || path.startsWith("/admin/")) return ["open/admin"];
        const name = path.slice("/settings/".length);
        if (path.startsWith("/settings/") && settings.has(name)) return ["open/" + name];
        return [];
    }

    function profile() {
        const password = document.getElementById("profile_password");
        const email = password?.form?.querySelector('input[name="email"]');
        if (!email) return;
        email.readOnly = true;
        password.disabled = true;
        password.hidden = true;
        password.parentElement.hidden = true;
        password.parentElement.inert = true;
        email.parentElement.dataset.appEmailNote = "";
    }

    function create(commands) {
        const main = document.createElement("main");
        main.id = "zuujis-app-browser-panel";
        const heading = document.createElement("h1");
        heading.textContent = "Do this in your browser";
        main.append(heading);
        const status = document.createElement("p");
        status.setAttribute("role", "status");
        for (const command of commands) {
            const button = document.createElement("button");
            button.type = "button";
            button.textContent = command === "signin" ? "Sign in with your browser" : "Open in your browser";
            listen(button, "click", event => {
                if (!event.isTrusted) return;
                if (command === "signin") status.textContent = "Finish signing in in your browser, then come back here.";
                assign(prefix + command);
            });
            main.append(button);
        }
        const back = document.createElement("a");
        back.href = "/";
        back.textContent = "Back to the desktop";
        main.append(status, back);
        return main;
    }

    function update() {
        if (!document.body) return;
        const path = location.pathname.replace(/\/+$/, "");
        const commands = actions(path);
        if (!commands.length) {
            panel?.remove();
            panel = undefined;
            displayed = undefined;
            document.body.inert = false;
            for (const field of disabled) field.disabled = false;
            disabled.clear();
            if (path === "/settings") profile();
            return;
        }
        if (displayed !== path || panel?.parentNode !== document.documentElement) {
            panel?.remove();
            panel = create(commands);
            displayed = path;
            document.documentElement.append(panel);
        }
        for (const field of document.querySelectorAll("input:not([type=hidden]):not(:disabled)")) {
            field.disabled = true;
            disabled.add(field);
        }
        document.body.inert = true;
    }

    new MutationObserver(update).observe(document, {childList: true, subtree: true});
    for (const method of ["pushState", "replaceState"]) {
        const original = history[method];
        history[method] = function (...args) {
            original.apply(this, args);
            update();
        };
    }
    addEventListener("popstate", update);
    addEventListener("pageshow", update);
    update();
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(`
        [data-app-email-note]::after { content: "Change your email address in your browser."; font-size: .875rem; }
        #zuujis-app-browser-panel { position: fixed; inset: 0; z-index: 2147483647; box-sizing: border-box;
            display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 1rem;
            overflow: auto; padding: 2rem; background: Canvas; color: CanvasText; text-align: center; font: 1rem system-ui; }
        #zuujis-app-browser-panel button { padding: .6rem 1rem; border: 1px solid; border-radius: .4rem; cursor: pointer; }
        #zuujis-app-browser-panel a { color: LinkText; text-decoration: underline; }
    `);
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
})();
