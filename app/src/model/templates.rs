//! The starter projects offered on an empty library.

use crate::icons as icon;

/// One sheet inside a project template.
pub(crate) struct TemplateSheet {
    pub(crate) title: &'static str,
    pub(crate) content: &'static str,
}

/// One starter group inside a project template.
pub(crate) struct TemplateGroup {
    pub(crate) name: &'static str,
    pub(crate) sheets: Vec<TemplateSheet>,
}

/// A starter project: named groups and sheets added to the library.
pub(crate) struct ProjectTemplate {
    pub(crate) key: &'static str,
    pub(crate) name: &'static str,
    pub(crate) icon: &'static str,
    pub(crate) description: &'static str,
    pub(crate) groups: Vec<TemplateGroup>,
}

pub(crate) fn template_group(name: &'static str, sheets: Vec<TemplateSheet>) -> TemplateGroup {
    TemplateGroup { name, sheets }
}

pub(crate) fn template_sheet(title: &'static str, content: &'static str) -> TemplateSheet {
    TemplateSheet { title, content }
}

/// Built-in starter projects. They are plain groups and sheets, so every
/// other feature (analysis, export, sync) works on them immediately.
pub(crate) fn project_templates() -> Vec<ProjectTemplate> {
    vec![
        ProjectTemplate {
            key: "novel",
            name: "Novel",
            icon: icon::BOOK_OPEN,
            description: "Manuscript chapters, characters, notes, and research",
            groups: vec![
                template_group(
                    "Manuscript",
                    vec![
                        template_sheet(
                            "Title Page",
                            "# Title Page\n\nTitle:\n\nAuthor:\n\nWord count:\n",
                        ),
                        template_sheet(
                            "Chapter One",
                            "# Chapter One\n\nStart the story here. Use the outline to keep the shape of the book in view.\n",
                        ),
                    ],
                ),
                template_group(
                    "Characters",
                    vec![
                        template_sheet(
                            "Protagonist",
                            "# Protagonist\n\n- Name:\n- Want:\n- Need:\n- Flaw:\n- Arc:\n",
                        ),
                        template_sheet(
                            "Antagonist",
                            "# Antagonist\n\n- Name:\n- Want:\n- Obstacle they create:\n",
                        ),
                    ],
                ),
                template_group(
                    "Notes",
                    vec![template_sheet(
                        "Story Notes",
                        "# Story Notes\n\n## Premise\n\n## Themes\n\n## Open questions\n\n- \n",
                    )],
                ),
                template_group(
                    "Research",
                    vec![template_sheet(
                        "Research",
                        "# Research\n\n- Sources\n- Places\n- Facts to check\n",
                    )],
                ),
            ],
        },
        ProjectTemplate {
            key: "blog",
            name: "Blog",
            icon: icon::GLOBE,
            description: "Drafts, published posts, and a running idea list",
            groups: vec![
                template_group(
                    "Drafts",
                    vec![template_sheet(
                        "Untitled draft",
                        "# Untitled draft\n\nOpen with the problem the reader has. Then show the fix.\n",
                    )],
                ),
                template_group(
                    "Published",
                    vec![template_sheet(
                        "Published posts",
                        "# Published posts\n\n- Title — date — link\n",
                    )],
                ),
                template_group(
                    "Ideas",
                    vec![template_sheet(
                        "Ideas",
                        "# Ideas\n\n- One idea per line, expand the good ones.\n",
                    )],
                ),
            ],
        },
        ProjectTemplate {
            key: "notes",
            name: "Notes",
            icon: icon::NOTEBOOK,
            description: "A clean inbox, daily notes, and an archive",
            groups: vec![
                template_group(
                    "Inbox",
                    vec![template_sheet(
                        "Inbox",
                        "# Inbox\n\nDrop anything here. Sort it later.\n",
                    )],
                ),
                template_group(
                    "Daily Notes",
                    vec![template_sheet(
                        "Today",
                        "# Today\n\n## Focus\n\n## Notes\n\n## Done\n",
                    )],
                ),
                template_group(
                    "Archive",
                    vec![template_sheet(
                        "Archive",
                        "# Archive\n\nReference material that is no longer active.\n",
                    )],
                ),
            ],
        },
        ProjectTemplate {
            key: "research",
            name: "Research",
            icon: icon::FLASK,
            description: "Sources, working notes, and a paper outline",
            groups: vec![
                template_group(
                    "Sources",
                    vec![template_sheet(
                        "Source list",
                        "# Source list\n\n- Author, *Title*, year. Link. What it supports.\n",
                    )],
                ),
                template_group(
                    "Notes",
                    vec![template_sheet(
                        "Working notes",
                        "# Working notes\n\n## Observations\n\n## Questions\n\n## Quotes\n",
                    )],
                ),
                template_group(
                    "Outline",
                    vec![template_sheet(
                        "Outline",
                        "# Outline\n\n(toc)\n\n## Introduction\n\n## Method\n\n## Findings\n\n## Discussion\n",
                    )],
                ),
            ],
        },
        ProjectTemplate {
            key: "blank",
            name: "Blank project",
            icon: icon::FOLDER,
            description: "One empty group with a single sheet",
            groups: vec![template_group(
                "Notes",
                vec![template_sheet(
                    "Untitled",
                    "# Untitled\n\nStart writing...\n",
                )],
            )],
        },
    ]
}
