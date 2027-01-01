public class CompareClassesOfInterfaces {
    static boolean isSame(Runnable task, CharSequence text) {
        return task.getClass() == text.getClass(); // error: NJS0001
    }

    public static void main(String[] args) {
        System.out.println(isSame(new Thread(), "text"));
    }
}
