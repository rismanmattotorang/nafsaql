# Web and Desktop parity run

38 of 38 steps pass on both the Web and the Desktop.

| Step | Web | Desktop | Web detail | Desktop detail |
|---|---|---|---|---|
| start | pass | pass | the page opened and the gateway answered its health check | the window opened and the gateway answered its health check |
| dock-icon | n/a | pass |  | the Dock shows the Nafs-Aql icon (512 px image set on the application) |
| chat-welcome | pass | pass | a new chat shows the welcome screen | a new chat shows the welcome screen |
| chat-slash-commands | pass | pass | typing / lists 8 commands | typing / lists the commands |
| chat-quick-answer | pass | pass | 2.6 s: 7 times 8 is 56. | 1.3 s: 7 times 8 is 56. |
| chat-queue-waiting | pass | pass | 1 question waiting while the first is answered | 1 question waiting while the first is answered |
| chat-queue-sent-in-order | pass | pass | The capital of France is Paris. / The capital of Japan is Tokyo. | The capital of France is Paris. / The capital of Japan is Tokyo. |
| chat-add-a-check | pass | pass | the check panel holds the expected answer 391 | the check panel holds the expected answer 391 |
| chat-checked-answer | pass | pass | 7.0 s: Step 1: Multiply 17 by 20: 17 * 20 = 340 Step 2: Multiply 17 by 3: 17 * 3 = 51 Step | 4.9 s: Step 1: Multiply 17 by 20: 17 * 20 = 340 Step 2: Multiply 17 by 3: 17 * 3 = 51 Step |
| chat-attach-file | pass | pass | meeting.txt is attached to the next question | meeting.txt is attached to the next question |
| chat-answer-from-file | pass | pass | 7.5 s: The meeting is on Thursday at 3 pm in room 4B. | 2.6 s: The meeting is on Thursday at 3 pm in room 4B. |
| chat-thorough-answer | pass | pass | 55.3 s: No. Factors: 13 and 17. | 57.6 s: No. Factors: 13 and 17. |
| chat-search-messages | pass | pass | 10 chats found for a phrase inside a message | 11 chats found for a phrase inside a message |
| palette | pass | pass | the palette lists 5 entries for “learn” | the palette lists 48 entries |
| learn-course-map | pass | pass | 75 lessons on the map | 75 lessons on the map |
| learn-lesson-duo | pass | pass | lesson n6 (KV cache, prefix cache and shadow prefill) opened | lesson n6 (KV cache, prefix cache and shadow prefill) opened |
| learn-scene | pass | pass | scene A conversation, turn by turn, in one model's cache on screen | scene n6-prefix on screen |
| learn-scene-glide | pass | pass | a click on the last step moves the scrub 174 → 1000 (of 1000) over frames at [176, 191, 21 | a click on the last step moves 0 → 8000 ms over frames at [0.0, 17.0, 6684.0] |
| learn-frame-time | pass | pass | 121 frames while the scene played: median 16.7 ms, 95th percentile 16.7 ms between frames | 35 frames drawn while the scene moved: median 4.5 ms, 95th percentile 5.1 ms (release buil |
| learn-scene-end | pass | pass | it stops at the end of the last step, 889 of 1000, with its caption (step 5 of 5) | it ends at Some(8000.0) with the last caption (step Some(4)) |
| learn-frames | pass | pass | lesson a1: figure frames, its frames decoded | lesson a1: figure a1-dot, its frames decoded |
| learn-exercise | pass | pass | a wrong answer is refused (False), “-0.2” is accepted (True) | a wrong answer is refused (Some(false)), “-0.2” is accepted (Some(true)) |
| learn-quiz | pass | pass | the right option of question 1 marks the lesson done | the right option of question 1 marks the lesson done |
| learn-layout | pass | pass | 300 elements in the lesson, none reach past its column | the takeaways box and the text around the last figure, wrapped inside their boxes |
| learn-dark | pass | pass | the course map in the other theme | the course map in the other theme |
| knowledge | pass | pass | 5 knowledge bases; the one opened lists 7 documents | 5 knowledge bases; the one opened lists 7 documents |
| files-memory | pass | pass | nafs://memory lists 5 entries | nafs://memory lists 5 entries |
| files-search | pass | pass | a search across documents, memories and skills found 20 | a search across documents, memories and skills found 10 |
| code-run-started | pass | pass | a harness run started with two tests | a harness run started with two tests |
| code-run-passed | pass | pass | 8 s, status verified | 0 s, status verified |
| rooms-live | pass | pass | joined over the WebSocket; 2 messages, 1 from the assistant | joined over the WebSocket; 2 messages, 1 from the assistant |
| status | pass | pass | the service status page | the service status page |
| settings | pass | pass | settings, with the keyboard list and the waiting options | settings, with the keyboard list and the waiting options |
| models-catalog | pass | pass | Settings lists models for the reasoning model (10); one default shown per role | Settings lists 7 models for the quick model and 7 for the reasoning model, one default eac |
| models-search | pass | pass | a Hugging Face search lists models a processor can run, with each engine's verdict | a Hugging Face search lists models a processor can run, with each engine's verdict |
| models-progress | pass | pass | the download shows its progress | the download shows its progress (downloading at 6.7 %) |
| models-download | pass | pass | the file was downloaded, matched Hugging Face's SHA-256, and its header says both engines  | the file was downloaded, matched Hugging Face's SHA-256 and its GGUF header was read |
| models-remove | pass | pass | the test file was removed again | the test file was removed again |
