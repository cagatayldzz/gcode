// Gives the page the thin, rounded scrollbars of the rest of the window. Run in every page before its own scripts.
(function () {
  const style = document.createElement("style");
  style.textContent =
    "::-webkit-scrollbar{width:10px;height:10px}" +
    "::-webkit-scrollbar-track,::-webkit-scrollbar-corner{background:transparent}" +
    "::-webkit-scrollbar-thumb{background:rgba(139,148,158,.35);border:2px solid transparent;border-radius:999px;background-clip:content-box}" +
    "::-webkit-scrollbar-thumb:hover{background-color:rgba(139,148,158,.55)}";
  const add = () => (document.head || document.documentElement).appendChild(style);
  if (document.documentElement) add();
  else document.addEventListener("DOMContentLoaded", add);
})();
