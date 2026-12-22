// Takes the toolbar of the marks out of sight, so that a picture of the page holds the marks alone.
(function () {
  const bar = document.querySelector("#workspace-annotations [data-bar]");
  if (bar) bar.style.display = "none";
})();
