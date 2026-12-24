"""Select artifacts only from the completed push build for this exact release."""
import json
import os
import subprocess
from pathlib import Path

REQUIRED = {"Windows checks and service IPC", "Linux service and packet engine",
            "OpenWrt router archives"}
MAC = "macOS service and packet engine"
OPTIONAL = {"Optional frozen macOS package", "router-wizard"}


def api(endpoint, *flags):
    return json.loads(subprocess.check_output(
        ["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/{endpoint}", *flags]))


def select_build(run, sha, mode, jobs):
    if (run.get("head_sha") != sha or run.get("event") != "push"
            or run.get("head_branch") != "main" or run.get("status") != "completed"):
        raise ValueError("Дождитесь завершения Desktop build and checks для этого коммита main.")
    # A failed-jobs rerun can leave successful jobs in an earlier attempt.
    latest = {}
    for job in sorted(jobs, key=lambda j: (j["run_attempt"], j["id"])):
        if job["head_sha"] != sha or job["run_id"] != run["id"]:
            raise ValueError("Проверка из другого запуска.")
        latest[job["name"]] = job
    for name in REQUIRED | {MAC}:
        if name not in latest:
            raise ValueError(f"Нет обязательной проверки {name}.")
    for name, job in latest.items():
        if job["status"] != "completed":
            raise ValueError(f"Проверка ещё идёт: {name}")
        if name == MAC or job["conclusion"] == "success":
            continue
        if name in OPTIONAL and job["conclusion"] == "skipped":
            continue
        raise ValueError(f"Не прошла проверка {name}.")
    mac = latest[MAC]
    if run["conclusion"] == "success" and mac["conclusion"] == "success":
        return True
    # Opt in only for a macOS job that never started executing any steps.
    if (mode == "allow-delay" and run["conclusion"] in ("cancelled", "failure")
            and mac["conclusion"] == "cancelled" and mac.get("steps") == []
            and mac["run_attempt"] == run["run_attempt"]):
        return False
    raise ValueError("Нужна успешная проверка macOS. Нельзя пропускать ошибки сборки или тестов.")


def main():
    sha = os.environ["GITHUB_SHA"]
    mode = os.environ["MACOS_MODE"]
    runs = api(f"actions/workflows/build.yml/runs?branch=main&head_sha={sha}&event=push&per_page=1")
    if not runs["workflow_runs"]:
        raise ValueError("Для этого коммита нет запуска Desktop build and checks в main.")
    run = runs["workflow_runs"][0]
    jobs = []
    for attempt in range(1, run["run_attempt"] + 1):
        pages = api(f"actions/runs/{run['id']}/attempts/{attempt}/jobs?per_page=100",
                    "--paginate", "--slurp")
        jobs.extend({**job, "run_attempt": attempt} for page in pages for job in page["jobs"])
    include = select_build(run, sha, mode, jobs)
    print("Checked build:", run["html_url"])
    if not include:
        print("::warning::macOS не получила runner. Предыдущий канал обновлений Mac сохраняется.")
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as out:
        print(f"run_id={run['id']}", file=out)
        print(f"include_mac={str(include).lower()}", file=out)


if __name__ == "__main__":
    try:
        main()
    except ValueError as exc:
        raise SystemExit(f"::error::{exc}") from exc
