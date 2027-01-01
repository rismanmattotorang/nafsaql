//! The update logic, driven the way a session drives it: keys in, commands out.

use crate::api::{ApiError, Chat, ChatSummary, StoredMessage};
use crate::app::*;
use crate::sse::{Check, Reply, StreamEvent};
use crate::theme::ThemeName;
use crate::tour::{ctrl, key, online, sample_chats, type_text};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use std::time::Duration;

fn press(app: &mut App, code: KeyCode) -> Vec<Command> {
    app.update(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}
fn press_ctrl(app: &mut App, c: char) -> Vec<Command> {
    app.update(Event::Key(KeyEvent::new(
        KeyCode::Char(c),
        KeyModifiers::CONTROL,
    )))
}
fn send(app: &mut App, text: &str) -> Vec<Command> {
    type_text(app, text);
    press(app, KeyCode::Enter)
}
fn net(app: &mut App, ev: StreamEvent) -> Vec<Command> {
    let g = app.stream_generation().expect("an answer is being written");
    app.update(Event::Net(Net::Stream(g, ev)))
}
fn tok(text: &str, slow: bool, reasoning: bool) -> StreamEvent {
    StreamEvent::Token {
        text: text.into(),
        slow,
        reasoning,
        round: 0,
    }
}
fn done(text: &str, slow: bool, assurance: &str) -> StreamEvent {
    StreamEvent::Done(Box::new(Reply {
        reply_id: "p1".into(),
        conversation_id: Some("c-new".into()),
        slow,
        assurance: assurance.into(),
        trace_state: "T".into(),
        text: text.into(),
        completion_tokens: 20,
        wall_ms: 2000,
        ..Default::default()
    }))
}
fn answer(app: &App) -> &Answer {
    app.last_answer().expect("an answer")
}
fn notice(app: &App) -> &str {
    app.notice.as_ref().map(|n| n.text.as_str()).unwrap_or("")
}

#[test]
fn a_question_streams_and_finishes() {
    let mut app = online(ThemeName::Dark);
    let cmds = send(&mut app, "What is 2 + 2?");
    let [Command::StartStream {
        generation,
        request,
    }] = cmds.as_slice()
    else {
        panic!("{cmds:?}")
    };
    assert_eq!(*generation, 1);
    assert_eq!(request.text, "What is 2 + 2?");
    assert_eq!(
        (
            request.conversation_id.as_ref(),
            request.force_slow,
            request.kb.as_ref(),
            request.rewind_to
        ),
        (None, None, None, None)
    );
    assert!(app.is_streaming() && app.composer.is_empty());
    assert_eq!(answer(&app).state, AnswerState::Waiting);

    net(
        &mut app,
        StreamEvent::Start {
            request_id: "r".into(),
            conversation_id: Some("c-new".into()),
            domain: "math".into(),
            backend: "smiley".into(),
        },
    );
    assert_eq!(app.chat_id.as_deref(), Some("c-new"));
    assert_eq!(app.chat_title, "What is 2 + 2?");
    net(
        &mut app,
        StreamEvent::Phase {
            state: "A".into(),
            label: "Drafting".into(),
        },
    );
    app.set_now(Duration::from_millis(1500));
    net(&mut app, tok("It ", false, false));
    app.set_now(Duration::from_millis(2500));
    net(&mut app, tok("is ", false, false));
    net(&mut app, tok("4.", false, false));
    let a = answer(&app);
    assert_eq!(
        (a.text(), a.who(), a.state.clone(), a.tokens),
        ("It is 4.", Who::System1, AnswerState::Writing, 3)
    );
    // Two more tokens in the second since the first one.
    assert_eq!(a.tokens_per_s(app.now()), Some(2.0));
    assert_eq!(a.elapsed_ms(app.now()), 1500);

    let cmds = net(
        &mut app,
        StreamEvent::Decision {
            escalate: false,
            rule: "fixed".into(),
            explanation: String::new(),
        },
    );
    assert!(cmds.is_empty());
    let cmds = net(&mut app, done("It is 4.", false, "unverified"));
    assert_eq!(cmds, vec![Command::StopStream, Command::FetchChats(None)]);
    assert!(!app.is_streaming());
    let a = answer(&app);
    assert_eq!(
        (a.state.clone(), a.who(), a.elapsed_ms(app.now())),
        (AnswerState::Done, Who::System1, 2000)
    );
    // The next question continues the same chat.
    let cmds = send(&mut app, "And 3 + 3?");
    let [Command::StartStream {
        generation: 2,
        request,
    }] = cmds.as_slice()
    else {
        panic!("{cmds:?}")
    };
    assert_eq!(request.conversation_id.as_deref(), Some("c-new"));
}

#[test]
fn escalation_hands_the_answer_to_system_2() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "hard question");
    net(&mut app, tok("draft", false, false));
    assert_eq!(answer(&app).who(), Who::System1);
    net(
        &mut app,
        StreamEvent::Verification {
            round: 0,
            check: Check {
                verifier: "exact_match".into(),
                passed: false,
                exact: true,
                evidence: None,
            },
        },
    );
    net(
        &mut app,
        StreamEvent::Decision {
            escalate: true,
            rule: "forced".into(),
            explanation: "the check failed".into(),
        },
    );
    let a = answer(&app);
    assert!(a.escalated);
    assert_eq!(a.who(), Who::System2);
    // The draft is no longer the answer, even before System 2 writes a word.
    assert_eq!(a.text(), "");
    assert_eq!(a.escalation.as_deref(), Some("the check failed"));
    net(
        &mut app,
        StreamEvent::Phase {
            state: "M".into(),
            label: "Thinking".into(),
        },
    );
    net(&mut app, tok("let me see", true, true));
    assert_eq!(answer(&app).text(), "");
    net(&mut app, tok("first try", true, false));
    assert_eq!(answer(&app).text(), "first try");
    // A rejected attempt is thrown away and the next one starts clean.
    net(
        &mut app,
        StreamEvent::Retry {
            round: 1,
            of: 3,
            with_feedback: true,
        },
    );
    assert_eq!(answer(&app).text(), "");
    net(&mut app, tok("second try", true, false));
    net(&mut app, done("second try", true, "verified"));
    let a = answer(&app);
    assert_eq!(
        (a.text(), a.who(), a.state.clone()),
        ("second try", Who::System2, AnswerState::Done)
    );
    assert_eq!(
        a.reply.as_ref().map(|r| r.assurance.as_str()),
        Some("verified")
    );
    assert_eq!(a.fast, "draft");
    assert_eq!(a.steps.len(), 3, "{:?}", a.steps);
    assert!(a.steps[2].contains("Attempt 1 of 3"));
}

#[test]
fn forced_system_2_needs_no_decision_event() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "/mode thorough");
    assert_eq!(app.mode, Mode::Thorough);
    let cmds = send(&mut app, "q");
    let [Command::StartStream { request, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}")
    };
    assert_eq!(request.force_slow, Some(true));
    net(&mut app, tok("hm", true, true));
    assert_eq!(answer(&app).who(), Who::System2);
    net(&mut app, tok("answer", true, false));
    assert_eq!(answer(&app).text(), "answer");
}

#[test]
fn esc_stops_the_answer_and_late_events_are_ignored() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "q");
    net(&mut app, tok("partial", false, false));
    app.set_now(Duration::from_secs(4));
    let cmds = press(&mut app, KeyCode::Esc);
    assert_eq!(cmds, vec![Command::StopStream]);
    assert!(!app.is_streaming());
    assert_eq!(answer(&app).state, AnswerState::Stopped);
    assert_eq!(answer(&app).text(), "partial");
    // What was already on the wire must not revive the answer.
    assert!(app
        .update(Event::Net(Net::Stream(1, tok(" more", false, false))))
        .is_empty());
    assert!(app.update(Event::Net(Net::StreamEnded(1, None))).is_empty());
    assert_eq!(answer(&app).text(), "partial");
    assert_eq!(answer(&app).state, AnswerState::Stopped);
    // Esc with nothing to stop does nothing.
    assert!(press(&mut app, KeyCode::Esc).is_empty());
}

#[test]
fn ctrl_c_once_stops_and_twice_quits() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "q");
    app.set_now(Duration::from_secs(10));
    assert_eq!(press_ctrl(&mut app, 'c'), vec![Command::StopStream]);
    assert_eq!(answer(&app).state, AnswerState::Stopped);
    assert!(notice(&app).contains("again to quit"));
    app.set_now(Duration::from_secs(11));
    assert_eq!(
        press_ctrl(&mut app, 'c'),
        vec![Command::StopStream, Command::Quit]
    );

    // When nothing is being written: the first press clears the box, the second leaves.
    let mut app = online(ThemeName::Dark);
    type_text(&mut app, "half a thought");
    assert!(press_ctrl(&mut app, 'c').is_empty());
    assert!(app.composer.is_empty());
    assert!(press_ctrl(&mut app, 'c').contains(&Command::Quit));

    // Too slow, or any other key in between, and it starts over.
    let mut app = online(ThemeName::Dark);
    press_ctrl(&mut app, 'c');
    app.set_now(app.now() + Duration::from_secs(3));
    app.update(Event::Tick);
    assert!(press_ctrl(&mut app, 'c').is_empty());
    press(&mut app, KeyCode::Char('x'));
    assert!(press_ctrl(&mut app, 'c').is_empty());
    // Ctrl-D leaves at once from an empty box.
    assert!(press_ctrl(&mut app, 'c').contains(&Command::Quit));
    let mut app = online(ThemeName::Dark);
    assert_eq!(
        press_ctrl(&mut app, 'd'),
        vec![Command::StopStream, Command::Quit]
    );
}

#[test]
fn errors_are_shown_and_ctrl_r_asks_again() {
    let mut app = online(ThemeName::Dark);
    // One finished exchange first, so that asking again has something to go back to.
    send(&mut app, "first");
    net(&mut app, done("one", false, "unverified"));
    send(&mut app, "second");
    net(&mut app, tok("par", false, false));
    let cmds = net(
        &mut app,
        StreamEvent::Error {
            code: "E_BACKEND_UNAVAILABLE".into(),
            message: "system2 is not reachable".into(),
        },
    );
    assert_eq!(cmds, vec![Command::StopStream]);
    let AnswerState::Failed(msg) = &answer(&app).state else {
        panic!("not failed")
    };
    assert!(msg.contains("model server is not running"), "{msg}");
    assert_eq!(app.turns.len(), 4);

    let cmds = press_ctrl(&mut app, 'r');
    let [Command::StartStream {
        generation: 3,
        request,
    }] = cmds.as_slice()
    else {
        panic!("{cmds:?}")
    };
    assert_eq!(request.text, "second");
    // Two stored messages come before the question that is asked again.
    assert_eq!(request.rewind_to, Some(2));
    assert_eq!(
        app.turns.len(),
        4,
        "the failed answer is replaced, not kept"
    );
    assert_eq!(answer(&app).state, AnswerState::Waiting);

    // The connection breaks: the answer fails and the status says the gateway is away.
    app.update(Event::Net(Net::StreamEnded(
        3,
        Some(ApiError::Unreachable("reset".into())),
    )));
    assert!(matches!(answer(&app).state, AnswerState::Failed(_)));
    assert_eq!(app.conn, Conn::Offline);

    // The stream closes without a final event.
    press_ctrl(&mut app, 'r');
    app.update(Event::Net(Net::StreamEnded(4, None)));
    assert_eq!(
        answer(&app).state,
        AnswerState::Failed("The answer stopped early.".into())
    );

    // A refusal before the stream starts (HTTP 400) reads as the gateway's own sentence.
    press_ctrl(&mut app, 'r');
    app.update(Event::Net(Net::StreamEnded(
        5,
        Some(ApiError::Http {
            status: 400,
            code: "E_BAD_REQUEST".into(),
            message: "the prompt is too long".into(),
        }),
    )));
    assert_eq!(
        answer(&app).state,
        AnswerState::Failed("the prompt is too long".into())
    );
}

#[test]
fn retry_with_nothing_to_retry_says_so() {
    let mut app = online(ThemeName::Dark);
    assert!(press_ctrl(&mut app, 'r').is_empty());
    assert!(notice(&app).contains("no question"));
    send(&mut app, "q");
    assert!(press_ctrl(&mut app, 'r').is_empty());
    assert!(notice(&app).contains("still being written"));
}

#[test]
fn enter_while_an_answer_is_written_keeps_the_text() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "first");
    let cmds = send(&mut app, "second");
    assert!(cmds.is_empty());
    assert_eq!(app.composer.text(), "second");
    assert!(notice(&app).contains("still being written"));
    // Commands still work while an answer is written.
    app.composer.take();
    send(&mut app, "/theme light");
    assert_eq!(app.theme.name, ThemeName::Light);
    assert!(app.is_streaming());
}

#[test]
fn slash_commands_run() {
    let mut app = online(ThemeName::Dark);
    assert!(send(&mut app, "/statsu").is_empty());
    assert_eq!(notice(&app), "There is no /statsu. Did you mean /status?");
    assert_eq!(send(&mut app, "/status"), vec![Command::FetchSystem]);
    assert_eq!(app.view, View::Status);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.view, View::Chat);

    send(&mut app, "/theme none");
    assert_eq!(app.theme.name, ThemeName::None);
    send(&mut app, "/theme");
    assert_eq!(app.theme.name, ThemeName::Dark);
    send(&mut app, "/theme pink");
    assert!(notice(&app).contains("dark, light and none"));

    send(&mut app, "/mode quick");
    assert_eq!(app.mode, Mode::Quick);
    send(&mut app, "/mode");
    assert_eq!(app.mode, Mode::Thorough);

    assert_eq!(send(&mut app, "/memory"), vec![Command::FetchMemory]);
    press(&mut app, KeyCode::Esc);
    assert_eq!(
        send(&mut app, "/memory add likes tea"),
        vec![Command::AddMemory("likes tea".into())]
    );
    assert_eq!(
        send(&mut app, "/files memory"),
        vec![Command::FsList("nafs://memory".into())]
    );
    press(&mut app, KeyCode::Esc);
    assert_eq!(
        send(&mut app, "/chats train"),
        vec![Command::FetchChats(Some("train".into()))]
    );
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.view, View::Chat);
    assert_eq!(
        send(&mut app, "/model"),
        vec![Command::FetchSystem, Command::FetchModelFiles]
    );
    press(&mut app, KeyCode::Esc);

    assert!(send(&mut app, "/copy").is_empty());
    assert!(
        send(&mut app, "/rename x").is_empty(),
        "a chat with no messages has nothing to rename"
    );
    send(&mut app, "q");
    net(
        &mut app,
        StreamEvent::Start {
            request_id: "r".into(),
            conversation_id: Some("c9".into()),
            domain: "other".into(),
            backend: "b".into(),
        },
    );
    net(&mut app, done("the answer", false, "unverified"));
    assert_eq!(
        send(&mut app, "/copy"),
        vec![Command::Copy("the answer".into())]
    );
    assert_eq!(
        send(&mut app, "/rename Better title"),
        vec![Command::RenameChat {
            id: "c9".into(),
            title: "Better title".into()
        }]
    );

    assert!(send(&mut app, "/new").is_empty());
    assert!(app.turns.is_empty() && app.chat_id.is_none());
    assert_eq!(
        send(&mut app, "/quit"),
        vec![Command::StopStream, Command::Quit]
    );
}

#[test]
fn kb_command_picks_searches_and_clears() {
    let mut app = online(ThemeName::Dark);
    assert!(send(&mut app, "/kb papers").is_empty());
    assert_eq!(app.kb, Some(("papers".into(), "Papers".into())));
    // The chosen base travels with the next question.
    let cmds = send(&mut app, "what is the gate?");
    let [Command::StartStream { request, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}")
    };
    assert_eq!(request.kb.as_deref(), Some("papers"));
    net(&mut app, done("x", false, "unverified"));

    // A name with a space, then the question for a search.
    let cmds = send(&mut app, "/kb product notes what changed in 0.3?");
    assert_eq!(
        cmds,
        vec![Command::SearchKnowledge {
            kb: "product_notes".into(),
            query: "what changed in 0.3?".into()
        }]
    );
    assert_eq!(app.view, View::Knowledge);
    let hits = app.knowledge.hits.as_ref().expect("the results screen");
    assert!(hits.loading);
    assert_eq!(hits.kb_name, "Product notes");
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.view, View::Chat);

    // An unambiguous beginning is enough; an unknown name says so.
    send(&mut app, "/kb prod");
    assert_eq!(app.kb.as_ref().map(|k| k.0.as_str()), Some("product_notes"));
    send(&mut app, "/kb nothing-like-this");
    assert!(notice(&app).contains("no knowledge base named"));
    send(&mut app, "/kb p");
    assert!(
        notice(&app).contains("no knowledge base named"),
        "two names begin with p"
    );
    send(&mut app, "/kb off");
    assert_eq!(app.kb, None);
    assert_eq!(send(&mut app, "/kb"), vec![Command::FetchKnowledgeBases]);
}

#[test]
fn the_completion_list_completes_and_runs() {
    let mut app = online(ThemeName::Dark);
    type_text(&mut app, "/sta");
    assert_eq!(app.completions().len(), 1);
    // Enter on a unique match runs it.
    assert_eq!(press(&mut app, KeyCode::Enter), vec![Command::FetchSystem]);
    assert_eq!(app.view, View::Status);
    press(&mut app, KeyCode::Esc);

    // Down picks the second match; Tab writes it out with room for what follows.
    type_text(&mut app, "/m");
    let names: Vec<String> = app
        .completions()
        .into_iter()
        .map(|c| c.replacement)
        .collect();
    assert_eq!(names, vec!["/memory", "/model", "/mode"]);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.popup_selected, 2);
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.composer.text(), "/mode ");
    // Arguments complete too.
    type_text(&mut app, "th");
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.composer.text(), "/mode thorough");
    assert!(app.completions().is_empty());
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Thorough);

    // A command that needs more is completed, not run.
    type_text(&mut app, "/ren");
    assert!(press(&mut app, KeyCode::Enter).is_empty());
    assert_eq!(app.composer.text(), "/rename ");
    // Esc closes the list by clearing the command.
    app.composer.set("/th");
    press(&mut app, KeyCode::Esc);
    assert!(app.composer.is_empty());
    // Knowledge-base names are offered.
    type_text(&mut app, "/kb pa");
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.composer.text(), "/kb Papers");
}

#[test]
fn a_path_is_a_question_not_a_command() {
    let mut app = online(ThemeName::Dark);
    let cmds = send(&mut app, "/etc/hosts is empty, is that a problem?");
    assert!(
        matches!(cmds.as_slice(), [Command::StartStream { .. }]),
        "{cmds:?}"
    );
}

#[test]
fn the_composer_takes_several_lines_and_pastes() {
    let mut app = online(ThemeName::Dark);
    type_text(&mut app, "line one");
    app.update(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT)));
    type_text(&mut app, "line two");
    press_ctrl(&mut app, 'j');
    app.update(Event::Paste("pasted\r\nmore".into()));
    assert_eq!(app.composer.text(), "line one\nline two\npasted\nmore");
    assert!(!app.is_streaming(), "nothing was sent by the line breaks");
    // Up moves inside the text before it reaches the history.
    press(&mut app, KeyCode::Up);
    type_text(&mut app, "!");
    assert_eq!(app.composer.text(), "line one\nline two\npast!ed\nmore");
    let cmds = press(&mut app, KeyCode::Enter);
    let [Command::StartStream { request, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}")
    };
    assert_eq!(request.text, "line one\nline two\npast!ed\nmore");
    // A blank box sends nothing.
    let mut app = online(ThemeName::Dark);
    type_text(&mut app, "   ");
    assert!(press(&mut app, KeyCode::Enter).is_empty());
}

#[test]
fn up_and_down_walk_the_history() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "first");
    net(&mut app, done("a", false, "unverified"));
    send(&mut app, "/status");
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Up);
    assert_eq!(app.composer.text(), "/status");
    press(&mut app, KeyCode::Up);
    assert_eq!(app.composer.text(), "first");
    press(&mut app, KeyCode::Up);
    assert_eq!(app.composer.text(), "first");
    press(&mut app, KeyCode::Down);
    assert_eq!(app.composer.text(), "/status");
    press(&mut app, KeyCode::Down);
    assert_eq!(app.composer.text(), "");
    // Text being typed is not replaced by Up.
    type_text(&mut app, "draft");
    press(&mut app, KeyCode::Up);
    assert_eq!(app.composer.text(), "draft");
}

#[test]
fn scrolling_stays_inside_the_transcript() {
    let mut app = online(ThemeName::Dark);
    app.max_scroll = 50;
    app.page = 10;
    press(&mut app, KeyCode::PageUp);
    assert_eq!(app.scroll, 9);
    app.update(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(app.scroll, 12);
    for _ in 0..10 {
        press(&mut app, KeyCode::PageUp);
    }
    assert_eq!(app.scroll, 50);
    app.update(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(app.scroll, 47);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.scroll, 0);
    press(&mut app, KeyCode::PageDown);
    assert_eq!(app.scroll, 0);
    // Sending a question returns to the newest text.
    app.scroll = 20;
    send(&mut app, "q");
    assert_eq!(app.scroll, 0);
}

#[test]
fn chats_open_rename_pin_delete_and_search() {
    let mut app = online(ThemeName::Dark);
    assert_eq!(press_ctrl(&mut app, 'o'), vec![Command::FetchChats(None)]);
    assert_eq!(app.view, View::Chats);
    app.update(Event::Net(Net::Chats(Ok(sample_chats()))));
    press(&mut app, KeyCode::Down);
    assert_eq!(
        press(&mut app, KeyCode::Char('p')),
        vec![Command::PinChat {
            id: "c-2".into(),
            pinned: true
        }]
    );
    assert_eq!(
        app.update(Event::Net(Net::Done(Action::PinChat, Ok(())))),
        vec![Command::FetchChats(None)]
    );

    // Rename: the title is offered for editing.
    press(&mut app, KeyCode::Char('r'));
    let Some(Overlay::Input { input, .. }) = &app.overlay else {
        panic!("no input")
    };
    assert_eq!(input.text(), "How long is the train trip?");
    press_ctrl(&mut app, 'u');
    type_text(&mut app, "Train");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Command::RenameChat {
            id: "c-2".into(),
            title: "Train".into()
        }]
    );
    assert!(app.overlay.is_none());

    // Delete asks first; anything but y keeps the chat.
    press(&mut app, KeyCode::Char('d'));
    assert!(matches!(app.overlay, Some(Overlay::Confirm { .. })));
    assert!(press(&mut app, KeyCode::Enter).is_empty());
    assert!(press(&mut app, KeyCode::Char('n')).is_empty());
    assert!(app.overlay.is_none());
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(
        press(&mut app, KeyCode::Char('y')),
        vec![Command::DeleteChat("c-2".into())]
    );
    app.update(Event::Net(Net::Done(
        Action::DeleteChat("c-2".into()),
        Ok(()),
    )));
    assert_eq!(notice(&app), "Chat deleted.");
    app.update(Event::Net(Net::Done(
        Action::DeleteChat("c-3".into()),
        Err(ApiError::Unreachable("x".into())),
    )));
    assert!(notice(&app).starts_with("Could not delete the chat."));

    // Search: every key asks the gateway again; Esc clears it.
    press(&mut app, KeyCode::Char('/'));
    assert_eq!(
        press(&mut app, KeyCode::Char('t')),
        vec![Command::FetchChats(Some("t".into()))]
    );
    assert_eq!(
        press(&mut app, KeyCode::Char('r')),
        vec![Command::FetchChats(Some("tr".into()))]
    );
    press(&mut app, KeyCode::Enter);
    assert!(!app.chats.searching && app.chats.query == "tr");
    assert_eq!(
        press(&mut app, KeyCode::Esc),
        vec![Command::FetchChats(None)]
    );
    assert_eq!(app.view, View::Chats);

    // Open: the stored conversation replaces the transcript.
    press(&mut app, KeyCode::Down);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Command::OpenChat("c-2".into())]
    );
    let chat = Chat {
        id: "c-2".into(),
        title: "Train".into(),
        messages: vec![
            StoredMessage {
                role: "user".into(),
                content: "How long?".into(),
                reply: None,
            },
            StoredMessage {
                role: "assistant".into(),
                content: "145 minutes".into(),
                reply: Some(Reply {
                    slow: true,
                    assurance: "verified".into(),
                    ..Default::default()
                }),
            },
        ],
    };
    app.update(Event::Net(Net::ChatOpened(Ok(chat))));
    assert_eq!(
        (app.view, app.chat_id.as_deref(), app.turns.len()),
        (View::Chat, Some("c-2"), 2)
    );
    assert_eq!(
        (answer(&app).text(), answer(&app).who()),
        ("145 minutes", Who::System2)
    );
    // Deleting the chat that is open clears the screen.
    app.update(Event::Net(Net::Done(
        Action::DeleteChat("c-2".into()),
        Ok(()),
    )));
    assert!(app.turns.is_empty() && app.chat_id.is_none());
}

#[test]
fn the_title_follows_the_gateway() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "q");
    net(
        &mut app,
        StreamEvent::Start {
            request_id: "r".into(),
            conversation_id: Some("c-1".into()),
            domain: "other".into(),
            backend: "b".into(),
        },
    );
    assert_eq!(app.chat_title, "q");
    app.update(Event::Net(Net::Chats(Ok(vec![ChatSummary {
        id: "c-1".into(),
        title: "A better title".into(),
        ..Default::default()
    }]))));
    assert_eq!(app.chat_title, "A better title");
}

#[test]
fn the_status_is_polled_and_recovers() {
    let mut app = App::new("http://127.0.0.1:8080", ThemeName::Dark);
    assert_eq!(
        app.start(),
        vec![
            Command::FetchSystem,
            Command::FetchChats(None),
            Command::FetchKnowledgeBases
        ]
    );
    assert_eq!(app.conn, Conn::Connecting);
    // No second request while the first is unanswered.
    app.set_now(Duration::from_secs(6));
    assert!(app.update(Event::Tick).is_empty());
    app.update(Event::Net(Net::System(Err(ApiError::Unreachable(
        "refused".into(),
    )))));
    assert_eq!(app.conn, Conn::Offline);
    assert!(!app.engine_down());
    assert_eq!(app.update(Event::Tick), vec![Command::FetchSystem]);
    // Back: the lists are loaded again.
    let cmds = app.update(Event::Net(Net::System(Ok(crate::tour::sample_system(
        false,
    )))));
    assert_eq!(
        cmds,
        vec![Command::FetchChats(None), Command::FetchKnowledgeBases]
    );
    assert_eq!(app.conn, Conn::Online);
    assert!(app.engine_down(), "System 2 is not running");
    // Online: every 5 seconds.
    app.set_now(Duration::from_secs(9));
    assert!(app.update(Event::Tick).is_empty());
    app.set_now(Duration::from_secs(11));
    assert_eq!(app.update(Event::Tick), vec![Command::FetchSystem]);
    // A request that never comes back is asked again after 10 seconds.
    app.set_now(Duration::from_secs(17));
    assert!(app.update(Event::Tick).is_empty());
    app.set_now(Duration::from_secs(22));
    assert_eq!(app.update(Event::Tick), vec![Command::FetchSystem]);
    app.update(Event::Net(Net::System(Err(ApiError::Unauthorized))));
    assert_eq!(app.conn, Conn::Unauthorized);
}

#[test]
fn notices_expire() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "/theme light");
    assert!(app.notice.is_some());
    app.set_now(app.now() + Duration::from_secs(5));
    app.update(Event::Tick);
    assert!(app.notice.is_none());
}

#[test]
fn engines_switch_after_a_confirmation() {
    let mut app = online(ThemeName::Dark);
    send(&mut app, "/model smiley");
    assert!(notice(&app).contains("already"));
    send(&mut app, "/model nope");
    assert!(notice(&app).contains("no engine named"));
    send(&mut app, "/model peregrine");
    assert!(matches!(app.overlay, Some(Overlay::Confirm { .. })));
    assert_eq!(
        press(&mut app, KeyCode::Char('y')),
        vec![Command::SetEngine("peregrine".into())]
    );
    assert_eq!(
        app.update(Event::Net(Net::Done(
            Action::SetEngine("peregrine".into()),
            Ok(())
        ))),
        vec![Command::FetchSystem]
    );
    let e = ApiError::Http {
        status: 503,
        code: "E_BACKEND_UNAVAILABLE".into(),
        message: "Peregrine: system1 is not reachable".into(),
    };
    app.update(Event::Net(Net::Done(
        Action::SetEngine("peregrine".into()),
        Err(e),
    )));
    assert_eq!(
        notice(&app),
        "Could not switch the engine. Peregrine: system1 is not reachable"
    );
}

#[test]
fn help_opens_everywhere_and_question_mark_can_be_typed() {
    let mut app = online(ThemeName::Dark);
    press(&mut app, KeyCode::Char('?'));
    assert!(matches!(app.overlay, Some(Overlay::Help { .. })));
    press(&mut app, KeyCode::Esc);
    type_text(&mut app, "why?");
    assert_eq!(app.composer.text(), "why?");
    assert!(app.overlay.is_none());
    key(&mut app, KeyCode::F(1));
    assert!(matches!(app.overlay, Some(Overlay::Help { .. })));
    // Keys do not reach the composer under the help.
    type_text(&mut app, "x");
    assert_eq!(app.composer.text(), "why?");
    press(&mut app, KeyCode::Char('q'));
    ctrl(&mut app, 'o');
    press(&mut app, KeyCode::Char('?'));
    assert!(matches!(app.overlay, Some(Overlay::Help { .. })));
}
