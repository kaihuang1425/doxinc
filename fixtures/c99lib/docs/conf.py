"""Sphinx configuration for the ring log fixture."""

import os
from pathlib import Path

HERE = Path(__file__).resolve().parent

project = "Ring Log"
extensions = ["breathe"]
html_theme = "basic"
html_copy_source = False
exclude_patterns = ["_build"]

nitpicky = True

breathe_projects = {
    "ringlog": os.environ.get("DOXINC_XML") or str(HERE.parent / "build" / "xml"),
}
breathe_default_project = "ringlog"
# Doxygen labels .h files as C++; render them with Sphinx's C domain.
breathe_domain_by_extension = {"h": "c"}
