async (name, args, timeout) => {
    const { selector, text, pixels } = args || {};
    const find = () => selector ? document.querySelector(selector) : document.body;
    const visible = e => e && e.getClientRects().length && getComputedStyle(e).visibility !== "hidden";
    const page = () => ({ url: location.href, title: document.title, state: document.readyState });
    if (name === "browser_wait") {
        const end = performance.now() + timeout;
        while (true) {
            const el = find();
            if (document.readyState !== "loading" && visible(el) &&
                (!text || (el.innerText || "").includes(text))) return page();
            if (performance.now() >= end) return { error: "Page condition timed out", ...page() };
            await new Promise(resolve => setTimeout(resolve, 80));
        }
    }
    if (name === "browser_scroll") {
        window.scrollBy({ top: pixels, behavior: "instant" });
        return { y: scrollY };
    }
    const el = find();
    if (!el) throw Error("No matching element");
    if (name === "browser_read") {
        function path(node) {
            const parts = [];
            while (node && node.nodeType === 1) {
                if (node.id && document.getElementById(node.id) === node) {
                    parts.unshift("#" + CSS.escape(node.id));
                    break;
                }
                let n = 1;
                for (let sib = node.previousElementSibling; sib; sib = sib.previousElementSibling) {
                    if (sib.localName === node.localName) n++;
                }
                parts.unshift(CSS.escape(node.localName) + ":nth-of-type(" + n + ")");
                node = node.parentElement;
            }
            return parts.join(" > ");
        }
        const elements = [];
        for (const node of el.querySelectorAll("a[href],button,input,select,textarea,[role=button],[contenteditable=true]")) {
            if (!visible(node)) continue;
            elements.push({ selector: path(node), tag: node.localName, type: node.type,
                label: (node.getAttribute("aria-label") || node.innerText || node.placeholder || node.name || "").slice(0, 160) });
            if (elements.length >= 100) break;
        }
        const body = el.innerText || "";
        return { ...page(), text: body.slice(0, 24000), truncated: body.length > 24000, elements };
    }
    if (!visible(el) || el.matches(":disabled")) throw Error("Target hidden or disabled");
    el.scrollIntoView({ block: "center", behavior: "instant" });
    el.focus();
    if (name === "browser_click") {
        el.click();
    } else if (name === "browser_fill") {
        if (el.isContentEditable) el.textContent = text;
        else {
            if (!el.matches("input,textarea") || el.readOnly || el.type === "file") throw Error("Not editable");
            const proto = el instanceof HTMLInputElement ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
            Object.getOwnPropertyDescriptor(proto, "value").set.call(el, text);
        }
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
    }
    return { ok: true };
}
