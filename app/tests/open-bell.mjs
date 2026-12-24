// The desktop scenes' way between the sidebar's two views: it starts on the projects, and Waiting for you shows after a
// press on the bell in the icon strip. A scene that reads or presses waiting rows calls `openBell` first. The press is
// the page's own click(), so the pointer and the keyboard stay where the scene has them.
const press = async (page, button) => {
  await page.locator(`.tool-rail ${button}`).evaluate((b) => { if (b.getAttribute("aria-pressed") !== "true") b.click(); });
  return page;
};

/** Shows Waiting for you, if it is not what shows. Returns `page`. */
export const openBell = (page) => press(page, ".waiting-bell");
/** Shows the projects, if they are not what shows. Returns `page`. */
export const openProjects = (page) => press(page, ".side-toggle");
