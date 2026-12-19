// Remembers what the desktop's Radio and Player bars say they are playing, for the app to read, and passes
// a widget button on to them. It gives the page nothing: the app asks, the page cannot call the app.
(() => {
    if (window !== window.top || location.origin !== "https://zuujis.com") return;
    const states = new Map();
    const frameOf = id => document.querySelector(`iframe[data-media-frame="desktop-${id}"]`);
    addEventListener("message", event => {
        const data = event.data;
        if (!data || data.zr !== 1 || data.type !== "state" || !data.state) return;
        for (const id of ["radio", "player"]) {
            const frame = frameOf(id);
            if (frame && event.source === frame.contentWindow && event.origin === frame.dataset.appOrigin) states.set(id, data.state);
        }
    });
    const text = value => (typeof value === "string" ? value.slice(0, 200) : "");
    Object.defineProperty(window, "zuujisApp", {value: Object.freeze({
        read() {
            const all = {};
            for (const [id, state] of states) {
                if (!frameOf(id)) continue;
                const radio = id === "radio";
                all[id] = {
                    title: text(radio ? state.station?.name : state.title),
                    subtitle: text(radio ? state.onair : state.subtitle),
                    playing: state.playing === true,
                    loading: state.loading === true,
                };
            }
            return all;
        },
        command(id, cmd) {
            const frame = frameOf(id);
            frame?.contentWindow?.postMessage({zr: 1, cmd}, frame.dataset.appOrigin);
        },
    })});
})();
