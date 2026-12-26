package declared;

public class Tasks<T extends Runnable> {
    public void all(Runnable... items) {
        System.out.println("tasks " + items.length);
    }
}
