
"use strict";

const given = JSON.parse(document.getElementById("data").textContent);
const element = (id) => document.getElementById(id);

element("name").placeholder = given.text.name;
element("create").textContent = given.text.create;
element("status").textContent = given.designs.length ? "" : given.text.empty;

for (const design of given.designs) {
  const card = document.createElement("a");
  card.href = design.url;
  card.textContent = design.title;
  const file = document.createElement("small");
  file.textContent = design.file;
  card.append(file);
  element("list").append(card);
}

element("new").addEventListener("submit", async (event) => {
  event.preventDefault();
  const answer = await fetch(`${location.pathname}?new=${encodeURIComponent(element("name").value)}`);
  const said = await answer.text();
  if (answer.ok) location.href = said;
  else element("status").textContent = said;
});
