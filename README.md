# Kravn on the computer

Ask for something and Kravn does it in the computer's own programs: "open Word and write a
letter to the bank", "open a terminal and run this". It works with any model that can use
tools, including local ones, because it reads the buttons and texts of each window and not an
image of it.

It runs on macOS, inside the Kravn desktop app.

## What it can do

Open programs and files, read a window, press buttons, write, use the menus, press keys and run
commands in a terminal you can see.

## What it asks

- The first time in each program, if it can use it: in this conversation, for ten minutes, or no.
- Before anything that is hard to undo, such as sending, buying or deleting.
- Each terminal command, with the same rules as any other command.

"No permissions" skips these questions. The rules you wrote to be asked still ask.

You can stop it at any moment. Stopping also takes back the permissions you gave.

## What it never does

- Use Kravn itself, password managers or the system's security settings.
- Write passwords.
- Use what is inside a code editor. It can open one.

What it reads in a window is sent to the model's provider, unless the model is local. A text in a
window could try to trick the model: the confirmations lower that risk, they don't remove it.

## Limits today

It doesn't see images or move the mouse, so a program that doesn't describe its buttons to the
system can only be used with menus and keys.

## License

Apache 2.0: [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).
