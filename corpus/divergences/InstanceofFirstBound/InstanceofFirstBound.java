import firstbound.Job;
import java.util.List;

public class InstanceofFirstBound {
    static boolean isList(Job<?> job) {
        // The value has the type `List<String>` by the first bound of its type variable.
        return job.list instanceof List<String>; // javac: error
    }

    public static void main(String[] args) {
        System.out.println(isList(new Job()));
    }
}
