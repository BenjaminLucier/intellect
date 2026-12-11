// Numbers a chapter's sections after the chapter: in chapter 5, the `##` headings are 5.1, 5.2,
// ... and the `###` headings under 5.1 are 5.1.1, 5.1.2, ... A chapter without a number (the
// introduction, or any prefix or suffix chapter) keeps plain headings.
//
// mdBook loads this at the end of the page, after the sidebar is drawn and before
// DOMContentLoaded. mdBook copies the headings into the sidebar's list of this page's sections
// on DOMContentLoaded, so that list gets the same numbers. The print page has no current
// chapter, so it is left alone.
(() => {
	const label = document.querySelector("#mdbook-sidebar a.active > strong");
	const main = document.querySelector("main");
	if (label === null || main === null) {
		return;
	}
	const chapter = label.textContent.trim().replace(/\.$/, "");

	const counts = [0, 0];
	for (const heading of main.querySelectorAll("h2, h3")) {
		const link = heading.querySelector("a.header");
		if (link === null) {
			continue;
		}
		const depth = heading.tagName === "H2" ? 0 : 1;
		counts[depth] += 1;
		if (depth === 0) {
			counts[1] = 0;
		}
		const number = document.createElement("span");
		number.className = "heading-number";
		number.textContent = [chapter, ...counts.slice(0, depth + 1)].join(".");
		link.prepend(number);
	}
})();
