async function launchLog() {
  const info = await window.sg.info();
  // A main-only grant cannot be used by the regular Work log or its tools.
  if (info.primary_logs) return launchPrimaryLogs(info);
  const app = new LogApp(info);
  await app.start();
  if (!info.check) return;
  if (info.direct_check) await runMainCheck(app);
  else if (info.sealed_changes) await runSealedChangesCheck(app);
  else if (info.fetch_example) await runFetchCheck(app);
  else if (info.workspace_writer) await runWriterCheck(app);
  else if (info.workspace && !info.practice && info.workspace_changes) await runWorkspaceChangesCheck(app);
  else if (info.workspace) await runManagerChecks(app);
  else if (info.selected_example) {
    await checkSelectedFiles(app);
  } else await runChecks(app);
}

launchLog().catch(() => {
  showFailure("Could not start the local log. Close this window and relaunch with an authorized checkout.");
  ui("empty").textContent = "Log unavailable";
});
