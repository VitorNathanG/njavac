public class ExceptionsWait {
    static void pause(Runnable monitor) throws InterruptedException {
        monitor.wait(1L);
    }

    public static void main(String[] args) throws InterruptedException {
        Thread.sleep(0L);
        System.out.println("slept");
        pause(new Thread());
    }
}
