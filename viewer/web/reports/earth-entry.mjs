// One document and one WebGL canvas own the entire live simulation.
if (window.jointView) {
  const url = new URL("flight-lab.html", import.meta.url);
  try {
    const response = await fetch(url, { cache: "no-cache" });
    if (!response.ok) throw Error("无法打开地球联合导航界面");
    const source = new DOMParser().parseFromString(
      await response.text(),
      "text/html",
    );
    source.querySelectorAll("script").forEach((script) => script.remove());
    for (const a of source.body.querySelectorAll("a[href]"))
      a.href = new URL(a.getAttribute("href"), url).href;
    const css = document.createElement("link");
    css.rel = "stylesheet";
    css.href = new URL("flight-lab.css?v=1.0.6", url);
    const styles = new Promise((done, fail) => {
      css.onload = done;
      css.onerror = () => fail(Error("无法载入场景样式"));
    });
    document.head.append(css);
    await styles;
    document.getElementById("archive-style").remove();
    document.getElementById("archive-layout").remove();
    document.title = source.title;
    document.body.classList.add("flight-deck", "deck-mounting");
    document.body.replaceChildren(...source.body.childNodes);
    await import("./flight-lab.mjs?v=1.1.0&atmosphere=1&weights=1&station-evidence=3&dual-code=7&rinex-validation=8&iq-atmosphere=1&ku-reference=1&satellite-replay=5&serial-evidence=3&nav-sol=2&code-separation=1&tdcp-overlap=2&velocity-handoff=1");
  } catch (error) {
    document.body.classList.remove("flight-deck", "deck-mounting");
    const status = document.createElement("section");
    status.style.cssText = "padding: 24px; color: #e3eeee; background: #13232a;";
    status.setAttribute("role", "alert");
    const title = document.createElement("h1");
    title.textContent = "三维飞行界面加载失败";
    const reason = document.createElement("p");
    reason.textContent = error.message;
    const retry = document.createElement("button");
    retry.type = "button";
    retry.textContent = "重新加载飞行界面";
    retry.onclick = () => location.reload();
    status.append(title, reason, retry);
    document.body.replaceChildren(status);
  }
}
