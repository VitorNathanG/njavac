package below;

public class RunTask<T extends Runnable> extends Task<T> implements Runnable {
    public void run() {
        System.out.println("run");
    }
}
