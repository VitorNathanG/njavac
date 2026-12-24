import java.io.Closeable;
import java.io.InputStream;
import java.io.Writer;
import java.util.Date;
import java.util.PrimitiveIterator;
import java.util.Properties;
import java.util.concurrent.Delayed;
import java.util.concurrent.TimeUnit;

public class InterfacesImplemented {
    static String describe(CharSequence text) {
        return text.length() + " " + text.isEmpty() + " " + text + " " + text.subSequence(0, 1);
    }

    static int total(PrimitiveIterator.OfInt numbers) {
        int sum = 0;
        while (numbers.hasNext()) {
            sum += numbers.nextInt();
        }
        return sum;
    }

    static void run(Runnable[] tasks) {
        for (int i = 0; i < tasks.length; i++) {
            tasks[i].run();
        }
    }

    public static void main(String[] args) {
        Stars stars = new Stars(3);
        System.out.println(describe(stars) + " " + stars.isEmpty() + stars.charAt(1));
        System.out.println(new StringBuilder().append(stars, 1, 3).append((CharSequence) stars));
        System.out.println(total(new Numbers(4)));
        Runnable[] tasks = {new Alarm(5), new Beep(), new LoudBeep(), stars};
        run(tasks);
        Object first = tasks[0];
        System.out.println((first instanceof Date) + " " + (first instanceof Runnable) + " " + (first instanceof CharSequence));
        System.out.println(((Date) tasks[0]).getTime() + " " + (tasks[3] == stars));
        Runnable chosen = args.length == 0 ? (Runnable) new Beep() : stars;
        chosen.run();
        Closeable input = new Source();
        System.out.println(((Source) input).read() + " " + (input instanceof InputStream));
        Delayed task = new Task();
        System.out.println(task.getDelay(TimeUnit.DAYS));
        Callback callback = new Finished();
        callback.finish();
        CharSequence missing = args.length == 0 ? null : stars;
        System.out.println((Stars) missing);
        Settings settings = new Settings();
        Runnable load = settings;
        load.run();
        System.out.println(settings.getProperty("key") + " " + settings.size());
        Runnable log = new Log();
        log.run();
        CharSequence worker = new NamedThread();
        System.out.println(worker.length() + " " + worker + " " + (worker instanceof Thread));
        System.out.println(((CharSequence) first).length());
    }
}

class Stars implements CharSequence, Runnable {
    private final int length;

    Stars(int length) {
        this.length = length;
    }

    public int length() {
        return length;
    }

    public char charAt(int index) {
        return '*';
    }

    // The bridge method has the result type of the interface.
    public Stars subSequence(int start, int end) {
        return new Stars(end - start);
    }

    public String toString() {
        String text = "";
        for (int i = 0; i < length(); i++) {
            text += charAt(i);
        }
        return text;
    }

    public void run() {
        System.out.println("stars");
    }
}

class Numbers implements PrimitiveIterator.OfInt {
    private int left;

    Numbers(int left) {
        this.left = left;
    }

    public boolean hasNext() {
        return left > 0;
    }

    public int nextInt() {
        return left--;
    }
}

class Alarm extends Date implements Runnable {
    Alarm(long time) {
        super(time);
    }

    public void run() {
        System.out.println("alarm " + getTime());
    }
}

class Beep implements Runnable {
    public void run() {
        System.out.println("beep");
    }
}

class LoudBeep extends Beep implements Runnable {
    public void run() {
        super.run();
        System.out.println("BEEP");
    }
}

class Source extends InputStream implements Closeable {
    public int read() {
        return 7;
    }
}

class Settings extends Properties implements Runnable {
    public void run() {
        setProperty("key", "value");
    }
}

class Log extends Writer implements Runnable {
    public void write(char[] text, int start, int length) {
        System.out.println(start + " " + length);
    }

    public void flush() {
    }

    public void close() {
    }

    public void run() {
        write(new char[3], 1, 2);
    }
}

class NamedThread extends Thread implements CharSequence {
    public int length() {
        return 4;
    }

    public char charAt(int index) {
        return 'w';
    }

    public CharSequence subSequence(int start, int end) {
        return this;
    }

    public String toString() {
        return "worker";
    }
}

class Task implements Delayed {
    public long getDelay(TimeUnit unit) {
        return unit == TimeUnit.DAYS ? 1 : 2;
    }

    public int compareTo(Delayed other) {
        return 0;
    }
}

// A subclass implements the method that this class calls.
abstract class Callback implements Runnable {
    void finish() {
        run();
        this.run();
    }
}

class Finished extends Callback {
    public void run() {
        System.out.println("finished");
    }
}
