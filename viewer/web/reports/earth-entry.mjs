// One document and one WebGL canvas own the entire live simulation.
if (window.jointView) {
  const url = new URL("flight-lab.html", import.meta.url);
  try {
    const response = await fetch(url);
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
    css.href = new URL("flight-lab.css", url);
    const styles = new Promise((done, fail) => {
      css.onload = done;
      css.onerror = () => fail(Error("无法载入场景样式"));
    });
    document.head.append(css);
    await styles;
    document.getElementById("archive-style").remove();
    document.getElementById("archive-layout").remove();
    document.title = source.title;
    document.body.replaceChildren(...source.body.childNodes);
    await import("./flight-lab.mjs");
  } catch (error) {
    document.body.textContent = error.message;
  }
}
