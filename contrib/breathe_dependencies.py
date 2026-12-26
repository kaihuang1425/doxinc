"""Optional Sphinx extension: rebuild every page that shows a changed symbol.

Breathe 5.1.0 notes which page uses an XML file only when it first loads that
file, so other pages that show the same file stay out of date after an edit. This
happens with stock Doxygen as well as with doxinc. The extension reports each use
to Sphinx's own dependency tracking. Only serial builds were tested.

In conf.py:

    sys.path.insert(0, "path/to/contrib")
    extensions = ["breathe", "breathe_dependencies"]
"""

from breathe import path_handler
from breathe.parser import DoxygenParser


def _note(app, project, name):
    app.env.note_dependency(path_handler.resolve_path(app, project.project_path(), name))


def setup(app):
    load_index, load_compound = DoxygenParser.parse_index, DoxygenParser.parse_compound

    def parse_index(self, project):
        _note(self.app, project, "index.xml")
        return load_index(self, project)

    def parse_compound(self, refid, project):
        _note(self.app, project, f"{refid}.xml")
        return load_compound(self, refid, project)

    DoxygenParser.parse_index = parse_index
    DoxygenParser.parse_compound = parse_compound
    return {"version": "1", "parallel_read_safe": True, "parallel_write_safe": True}
