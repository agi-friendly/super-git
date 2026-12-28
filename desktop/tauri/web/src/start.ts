async function launchLog() {
  const info = await window.sg.info();
  const app = new LogApp(info);
  await app.start();
  if (info.check) await (info.workspace ? runManagerChecks(app) : runChecks(app));
}

launchLog().catch(() => {
  showFailure("Could not start the local log. Close this window and relaunch with an authorized checkout.");
  ui("empty").textContent = "Log unavailable";
});
