import java.io.InputStream;
import java.util.Date;

public class InheritanceLibrary {
    static String use(Runnable runnable) {
        runnable.run();
        return runnable.toString();
    }

    public static void main(String[] args) {
        Worker worker = new Worker("worker");
        System.out.println(use(worker) + worker.runs + Worker.MAX_PRIORITY);
        System.out.println(worker.getName() + worker.state() + (worker.getState() == Thread.State.NEW));
        InputStream input = new Countdown(3);
        Countdown countdown = (Countdown) input;
        System.out.println(countdown.read(new byte[0], 0, 0) + " " + countdown.all());
        Day day = new Day(5);
        Date date = day;
        System.out.println(day.getTime() + " " + date.toString() + " " + date.compareTo(new Date(9)));
        System.out.println(day.after(date) + " " + day.equals(new Date(5L * Day.LENGTH)));
        Comparable comparable = day;
        System.out.println(comparable instanceof Day);
        Amount amount = new Amount();
        Number number = amount;
        System.out.println(number.byteValue() + number.doubleValue() + amount.shortValue());
        System.out.println(new Dice(4).roll() + " " + new Dice(4).nextInt(1));
    }
}

class Worker extends Thread {
    int runs;

    Worker(String name) {
        super(name);
        setDaemon(true);
    }

    public void run() {
        super.run();
        runs += getName().length();
    }

    public final String toString() {
        return "worker " + isDaemon() + " ";
    }

    State state() {
        State state = State.NEW;
        return state == super.getState() ? state : null;
    }
}

class Countdown extends InputStream {
    private int left;

    Countdown(int left) {
        this.left = left;
    }

    public int read() {
        return --left;
    }

    public int read(byte[] bytes, int from, int length) {
        return length - 7;
    }

    String all() {
        String text = "";
        for (int next = read(); next >= 0; next = read()) {
            text += next;
        }
        return text;
    }
}

class Day extends Date {
    static final long LENGTH = 24 * 60 * 60 * 1000;

    Day(int number) {
        super(number * LENGTH);
    }

    public String toString() {
        return "day " + getTime() / LENGTH;
    }

    public int compareTo(Date other) {
        return 10 * super.compareTo(other);
    }
}

class Amount extends Number {
    public int intValue() {
        return 300;
    }

    public long longValue() {
        return 1L << 33;
    }

    public float floatValue() {
        return 0.5f;
    }

    public double doubleValue() {
        return floatValue() * 3;
    }
}

class Dice extends java.util.Random {
    int bits;

    Dice(int bits) {
        this.bits = bits;
    }

    protected int next(int count) {
        return bits;
    }

    int roll() {
        return nextInt() + this.next(1);
    }
}
